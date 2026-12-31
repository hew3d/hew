// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate (no document a user keeps is built here).
#![allow(clippy::disallowed_methods)]

//! Ruling d1, the part that needs only the importer: a group at the world
//! level that is painted with a textured material (house.skp's "Slab") opens
//! with SketchUp's own default frame on its unpainted faces, corner for
//! corner against the `.dae` SketchUp exported from the same model.
//!
//! The cases that need a Hew-written `.skp` (placements of one definition,
//! solid colors, own paint) are in `crates/skp-export/tests/
//! instance_paint_frames.rs`, which has the exporter.

use kernel::{ImportNode, ImportScene, MeshRecipe, Point3, UvFrame};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
        )
        .join("tests/fixtures")
        .join(name),
    )
    .unwrap_or_else(|e| panic!("fixture {name} unreadable: {e}"))
}

/// The mesh named `name`, wherever it sits in the scene (roots, groups,
/// definitions).
fn find_mesh<'a>(scene: &'a ImportScene, name: &str) -> Option<&'a MeshRecipe> {
    fn walk<'a>(nodes: &'a [ImportNode], name: &str) -> Option<&'a MeshRecipe> {
        for n in nodes {
            match n {
                ImportNode::Mesh(m) if m.name == name => return Some(m),
                ImportNode::Group { children, .. } => {
                    if let Some(m) = walk(children, name) {
                        return Some(m);
                    }
                }
                _ => {}
            }
        }
        None
    }
    walk(&scene.roots, name).or_else(|| scene.defs.iter().find_map(|d| walk(&d.children, name)))
}

fn apply(f: &UvFrame, p: Point3) -> [f64; 2] {
    [
        f.s.x * p.x + f.s.y * p.y + f.s.z * p.z + f.u0,
        f.t.x * p.x + f.t.y * p.y + f.t.z * p.z + f.v0,
    ]
}

/// SketchUp's default frame for a face with an axis normal (frame-facts
/// section 1, measured from house.dae): (u axis, v axis).
fn fixture_axes(n: [i64; 3]) -> ([f64; 3], [f64; 3]) {
    match n {
        [0, 0, 1] => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        [0, 0, -1] => ([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        [1, 0, 0] => ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        [-1, 0, 0] => ([0.0, -1.0, 0.0], [0.0, 0.0, 1.0]),
        [0, 1, 0] => ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        [0, -1, 0] => ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        other => panic!("not an axis normal: {other:?}"),
    }
}

fn newell_axis(m: &MeshRecipe, face: &[usize]) -> [i64; 3] {
    let mut n = [0.0f64; 3];
    for i in 0..face.len() {
        let a = m.positions[face[i]];
        let b = m.positions[face[(i + 1) % face.len()]];
        n[0] += (a.y - b.y) * (a.z + b.z);
        n[1] += (a.z - b.z) * (a.x + b.x);
        n[2] += (a.x - b.x) * (a.y + b.y);
    }
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    [0, 1, 2].map(|d| (n[d] / len).round() as i64)
}

/// A whole-tile shift of a coordinate is invisible.
fn same_mod_1(a: f64, b: f64) -> bool {
    let d = a - b;
    (d - d.round()).abs() < 1e-6
}

/// The "Slab" group of house.skp is a 360 x 360 x 4 in box painted with the
/// 12 in tile "[Carpet Loop Pattern]", its six faces unpainted and with no
/// face-texture record of their own. SketchUp draws them with its default
/// frame; the importer must write that frame, corner for corner.
///
/// Covers ruling d1 "earlier list": house.skp Slab opens with the six FIXTURE
/// frames of the sheet. Also settles whether a world-level group's inherited
/// paint takes the same path as a component placement's (see the results
/// file for the answer this run recorded).
#[test]
fn the_slab_opens_with_sketchups_default_frame_on_all_six_faces() {
    let out = skp_import::import(&fixture("house.skp")).expect("imports");
    let slab = find_mesh(&out.scene, "Slab").expect("a mesh named Slab");
    assert_eq!(slab.faces.len(), 6, "the slab is a box");
    let tile = 12.0 * 0.0254;
    let mut normals = std::collections::BTreeSet::new();
    for (i, face) in slab.faces.iter().enumerate() {
        let n = newell_axis(slab, face);
        normals.insert(n);
        let frame = slab
            .face_uv_frames
            .get(i)
            .copied()
            .flatten()
            .unwrap_or_else(|| panic!("face {i} (normal {n:?}) carries no frame of its own"));
        let (ua, va) = fixture_axes(n);
        for &vi in face {
            let p = slab.positions[vi];
            let want = [
                (p.x * ua[0] + p.y * ua[1] + p.z * ua[2]) / tile,
                (p.x * va[0] + p.y * va[1] + p.z * va[2]) / tile,
            ];
            let got = apply(&frame, p);
            assert!(
                same_mod_1(got[0], want[0]) && same_mod_1(got[1], want[1]),
                "face {i} normal {n:?} corner {p:?}: uv {got:.6?}, SketchUp's {want:.6?}"
            );
        }
    }
    assert_eq!(normals.len(), 6, "all six axis normals checked");
}

/// The same six faces against the UVs SketchUp itself wrote into house.dae
/// (the ground truth the FIXTURE table was fitted from), corner for corner,
/// whole tiles allowed.
///
/// Covers ruling d1 "earlier list": Slab corner for corner vs house.dae.
#[test]
fn the_slab_agrees_with_the_dae_sketchup_exported_corner_for_corner() {
    let out = skp_import::import(&fixture("house.skp")).expect("imports");
    let slab = find_mesh(&out.scene, "Slab").expect("a mesh named Slab in the .skp");
    let dae = dae_import::import(&fixture("house.dae"), &dae_import::ImageMap::new())
        .expect("the dae parses")
        .scene;
    // The dae mesh for the slab: the one whose box is the slab's.
    let bounds = |m: &MeshRecipe| {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for p in &m.positions {
            for (d, v) in [p.x, p.y, p.z].into_iter().enumerate() {
                lo[d] = lo[d].min(v);
                hi[d] = hi[d].max(v);
            }
        }
        (lo, hi)
    };
    let (slo, shi) = bounds(slab);
    let mut dae_meshes = Vec::new();
    fn collect<'a>(nodes: &'a [ImportNode], scene: &'a ImportScene, out: &mut Vec<&'a MeshRecipe>) {
        for n in nodes {
            match n {
                ImportNode::Mesh(m) => out.push(m),
                ImportNode::Group { children, .. } => collect(children, scene, out),
                ImportNode::Instance { def, .. } => collect(&scene.defs[*def].children, scene, out),
            }
        }
    }
    collect(&dae.roots, &dae, &mut dae_meshes);
    let twin = dae_meshes
        .into_iter()
        .find(|m| {
            let (lo, hi) = bounds(m);
            (0..3).all(|d| (lo[d] - slo[d]).abs() < 1e-3 && (hi[d] - shi[d]).abs() < 1e-3)
        })
        .expect("the dae holds the slab's box");
    assert_eq!(twin.faces.len(), 6);
    for (i, face) in slab.faces.iter().enumerate() {
        let n = newell_axis(slab, face);
        let j = twin
            .faces
            .iter()
            .position(|f| newell_axis(twin, f) == n)
            .expect("the dae face on the same side");
        let want = twin.face_uv_frames[j].expect("the dae face has UVs");
        let got = slab
            .face_uv_frames
            .get(i)
            .copied()
            .flatten()
            .unwrap_or_else(|| panic!("face {i} (normal {n:?}) carries no frame of its own"));
        for &vi in face {
            let p = slab.positions[vi];
            let (g, w) = (apply(&got, p), apply(&want, p));
            assert!(
                same_mod_1(g[0], w[0]) && same_mod_1(g[1], w[1]),
                "face {i} normal {n:?} corner {p:?}: Hew {g:.6?}, SketchUp's dae {w:.6?}"
            );
        }
    }
}
