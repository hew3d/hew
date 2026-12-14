//! Specs for splitting faces past the import planarity gate
//! (`tol::IMPORT_PLANE_DIST`) into flat pieces during an import build.
//! No point moves, none is added, the new diagonals are soft, and the
//! count is reported in `ImportReport::faces_split`.

use kernel::{Document, ImportNode, ImportScene, MeshRecipe, Point3};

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

/// Closed box `s` on a side, corner 6 (+x,+y,+z) raised by `lift`: only the
/// top quad stops being flat.
fn warped_box(s: f64, lift: f64) -> MeshRecipe {
    let p = |x: f64, y: f64, z: f64| Point3::new(x * s, y * s, z * s);
    let mut pos = vec![
        p(0.0, 0.0, 0.0),
        p(1.0, 0.0, 0.0),
        p(1.0, 1.0, 0.0),
        p(0.0, 1.0, 0.0),
        p(0.0, 0.0, 1.0),
        p(1.0, 0.0, 1.0),
        p(1.0, 1.0, 1.0),
        p(0.0, 1.0, 1.0),
    ];
    pos[6].z += lift;
    recipe(
        "box",
        pos,
        vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ],
    )
}

/// Tetrahedron a,b,c,d whose bottom face is the quad (a,d,c,b), warped by
/// `lift` at c. The other two faces (a,b,c) and (a,c,d) already use the
/// diagonal a-c, so only b-d can split the quad.
fn warped_tetra(lift: f64) -> MeshRecipe {
    let pos = vec![
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(0.1, 0.0, 0.0),
        Point3::new(0.1, 0.1, lift),
        Point3::new(0.0, 0.1, 0.0),
    ];
    recipe(
        "tetra",
        pos,
        vec![vec![0, 3, 2, 1], vec![0, 1, 2], vec![0, 2, 3]],
    )
}

fn skipped_text(r: &kernel::ImportReport) -> String {
    r.skipped
        .iter()
        .map(|s| format!("{}: {}", s.name, s.reason))
        .collect::<Vec<_>>()
        .join("; ")
}

fn ingest(m: MeshRecipe) -> (kernel::ImportReport, Document) {
    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene(vec![m]), vec![]).unwrap();
    (report, doc)
}

/// Asserts the whole contract for a split mesh built from `input`.
fn assert_split_ok(make: impl Fn() -> MeshRecipe) {
    let input = make();
    let (r, doc) = ingest(make());
    assert!(r.skipped.is_empty(), "skipped: {}", skipped_text(&r));
    assert_eq!(r.objects_created, 1);
    assert_eq!(r.watertight, 1);
    assert!(r.faces_split >= 1, "faces_split = {}", r.faces_split);
    let ids = doc.visible_object_ids();
    let obj = doc.object(ids[0]).unwrap();
    assert_eq!(
        obj.vertices().len(),
        input.positions.len(),
        "no point added"
    );
    for (_, v) in obj.vertices().iter() {
        assert!(
            input.positions.contains(&v.position),
            "vertex {:?} is not an input position",
            v.position
        );
    }
    assert!(
        obj.edges().values().any(|e| e.soft),
        "the split diagonal is soft"
    );
}

#[test]
fn kilometer_box_with_corner_raised_5mm_is_split_not_skipped() {
    assert_split_ok(|| warped_box(1000.0, 0.005));
}

#[test]
fn ten_cm_box_with_quad_warped_6mm_is_split_not_skipped() {
    assert_split_ok(|| warped_box(0.1, 0.006));
}

#[test]
fn split_avoids_a_diagonal_another_face_already_uses() {
    // Control: the flat version builds watertight today.
    let (r, _) = ingest(warped_tetra(0.0));
    assert!(
        r.skipped.is_empty(),
        "control skipped: {}",
        skipped_text(&r)
    );
    assert_eq!(r.watertight, 1, "control is watertight");
    assert_eq!(r.faces_split, 0);

    // Setup check: a-c (0-2) is an edge of two faces other than the quad.
    let m = warped_tetra(0.006);
    let uses_ac = m.faces[1..]
        .iter()
        .filter(|f| {
            (0..f.len()).any(|i| {
                let (p, q) = (f[i], f[(i + 1) % f.len()]);
                (p == 0 && q == 2) || (p == 2 && q == 0)
            })
        })
        .count();
    assert_eq!(uses_ac, 2);

    let (r, doc) = ingest(m);
    assert!(r.skipped.is_empty(), "skipped: {}", skipped_text(&r));
    assert_eq!(r.objects_created, 1);
    assert_eq!(r.watertight, 1);
    assert_eq!(r.faces_split, 1);
    let ids = doc.visible_object_ids();
    let obj = doc.object(ids[0]).unwrap();
    assert_eq!(obj.vertices().len(), 4);
    assert!(obj.edges().values().any(|e| e.soft));
}

#[test]
fn flat_mesh_reports_no_split() {
    let m = warped_box(1.0, 0.0);
    let nfaces = m.faces.len();
    let (r, doc) = ingest(m);
    assert!(r.skipped.is_empty());
    assert_eq!(r.watertight, 1);
    assert_eq!(r.faces_split, 0);
    let ids = doc.visible_object_ids();
    let obj = doc.object(ids[0]).unwrap();
    assert_eq!(obj.faces().len(), nfaces);
    assert!(!obj.edges().values().any(|e| e.soft));
}

#[test]
fn other_topology_errors_still_skip_the_mesh() {
    let mut m = warped_box(1000.0, 0.005);
    m.faces.push(vec![0, 1, 99]);
    m.face_materials.push(kernel::NO_MATERIAL);
    m.face_uv_frames.push(None);
    m.face_holes.push(Vec::new());
    let (r, _) = ingest(m);
    assert_eq!(r.skipped.len(), 1);
    assert_eq!(r.objects_created, 0);
    assert_eq!(r.faces_split, 0);
}
