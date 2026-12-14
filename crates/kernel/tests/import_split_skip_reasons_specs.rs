//! Oracle for telling the skip kinds apart in `ImportReport::skipped`.
//!
//! A skipped mesh carries the kernel's sentence in `reason`, and a mesh
//! the split gave up on for want of work budget used to say the same
//! "face N is not planar" as one whose face truly cannot be split. The app
//! cannot give each its own plain words from a sentence, so every skipped
//! entry also carries a stable `code`.
//!
//! Carrier: `SkippedMesh::code: &'static str`, one of the snake_case codes
//! `non_manifold_edge`, `split_too_complex` and `non_planar_face`, empty
//! for any other cause (the sentence stays in `reason`), plus
//! `TopologyError::SplitTooComplex { face }`, which the split returns when
//! its work budget ran out on a face.

use std::sync::mpsc;
use std::time::Duration;

use kernel::{Document, ImportNode, ImportReport, ImportScene, MeshRecipe, Point3};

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

/// (code, reason) of every skipped entry, ingesting under a wall-clock
/// guard so a hang fails the test instead of the run.
fn skips(make: impl FnOnce() -> MeshRecipe + Send + 'static) -> Vec<(String, String)> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut doc = Document::new();
        let (r, _): (ImportReport, _) = doc.ingest(scene(make()), vec![]).unwrap();
        let out: Vec<(String, String)> = r
            .skipped
            .iter()
            .map(|s| (s.code.to_string(), s.reason.clone()))
            .collect();
        let _ = tx.send((out, r.objects_created));
    });
    let (out, objects) = rx
        .recv_timeout(Duration::from_secs(30))
        .expect("ingest did not finish in 30 s");
    assert_eq!(objects, 0, "the mesh must be skipped");
    out
}

/// Two triangles that both run the directed edge 0 -> 1: no warped face
/// anywhere, so the split is never tried.
fn inconsistent_winding() -> MeshRecipe {
    recipe(
        "nm",
        vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(0.0, -1.0, 0.0),
        ],
        vec![vec![0, 1, 2], vec![0, 1, 3]],
    )
}

/// A tetrahedron whose bottom quad is warped 5 mm at one corner and whose
/// other faces already hold both of the quad's diagonals (plus a face that
/// repeats an edge direction), so no split can make it close. Whether the
/// build stops on the first try or on the split mesh, the report names a
/// closing failure.
fn warped_mesh_that_cannot_close() -> MeshRecipe {
    recipe(
        "tetra",
        vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(0.1, 0.0, 0.0),
            Point3::new(0.1, 0.1, 0.005),
            Point3::new(0.0, 0.1, 0.0),
        ],
        vec![
            vec![0, 3, 2, 1],
            vec![0, 1, 2],
            vec![0, 2, 3],
            vec![1, 2, 3],
        ],
    )
}

/// One warped ring of `n` points shaped like a comb (reflex corners all
/// along it), which exhausts the per-mesh work budget at about 5,000
/// points and is left unsplit (measured: about 40 ms to skip).
fn comb(n: usize) -> MeshRecipe {
    let teeth = n / 2;
    let z = |k: usize| 0.01 * (k % 3) as f64;
    let mut pts: Vec<Point3> = (0..teeth)
        .map(|k| Point3::new(k as f64 * 0.01, 0.0, z(k)))
        .collect();
    for k in (0..teeth).rev() {
        let y = if k % 2 == 0 { 1.0 } else { 0.1 };
        pts.push(Point3::new(k as f64 * 0.01, y, z(k)));
    }
    let ring: Vec<usize> = (0..pts.len()).collect();
    recipe("comb", pts, vec![ring])
}

/// A warped pentagram: its ring crosses itself, no flat pieces can be cut
/// along its own points, and it is tiny, so the budget is nowhere near
/// spent. This is the one skip that is truly "not flat".
fn pentagram() -> MeshRecipe {
    let pts = (0..5)
        .map(|k| {
            let a = std::f64::consts::TAU * (2 * k) as f64 / 5.0;
            Point3::new(
                kernel::trig::cos(a),
                kernel::trig::sin(a),
                0.01 * (k % 2) as f64,
            )
        })
        .collect();
    recipe("star", pts, vec![vec![0, 1, 2, 3, 4]])
}

#[test]
fn a_mesh_that_does_not_close_is_coded_non_manifold_edge() {
    let s = skips(inconsistent_winding);
    assert_eq!(s.len(), 1, "{s:?}");
    assert_eq!(s[0].0, "non_manifold_edge", "{s:?}");
}

#[test]
fn a_warped_mesh_that_does_not_close_is_coded_non_manifold_edge() {
    let s = skips(warped_mesh_that_cannot_close);
    assert_eq!(s.len(), 1, "{s:?}");
    assert_eq!(s[0].0, "non_manifold_edge", "{s:?}");
}

#[test]
fn a_budget_exhausted_split_is_coded_split_too_complex() {
    let s = skips(|| comb(5000));
    assert_eq!(s.len(), 1, "{s:?}");
    assert_eq!(s[0].0, "split_too_complex", "{s:?}");
    assert!(
        !s[0].1.contains("not planar"),
        "the sentence must not claim the face is not planar: {}",
        s[0].1
    );
}

#[test]
fn a_ring_that_cannot_be_split_at_all_is_still_coded_non_planar_face() {
    let s = skips(pentagram);
    assert_eq!(s.len(), 1, "{s:?}");
    assert_eq!(s[0].0, "non_planar_face", "{s:?}");
    assert!(s[0].1.contains("not planar"), "{}", s[0].1);
}

#[test]
fn the_three_kinds_are_told_apart() {
    let a = skips(inconsistent_winding).remove(0).0;
    let b = skips(|| comb(5000)).remove(0).0;
    let c = skips(pentagram).remove(0).0;
    assert!(a != b && b != c && a != c, "{a} / {b} / {c}");
}

#[test]
fn a_small_comb_still_splits_so_only_budget_exhaustion_is_too_complex() {
    let mut doc = Document::new();
    let (r, _) = doc.ingest(scene(comb(20)), vec![]).unwrap();
    assert!(r.skipped.is_empty(), "{}", r.skipped.len());
    assert_eq!(r.faces_split, 1);
}
