//! Spec: when a warped face is split, the diagonals avoid every edge
//! another face already uses whenever a triangulation that does so exists
//! (a reused edge would put a third and fourth face on it).

use kernel::{Document, ImportNode, ImportScene, MeshRecipe, Point3};

/// A warped (1.88 mm) 7-gon from a corpus mesh, in ring order. Its points
/// 3 and 5 (1611 and 1613) are reflex-adjacent: the ear at 4 would use the
/// chord 3-5, which the tetrahedron below already uses.
const RING: [[f64; 3]; 7] = [
    [20.097449219, -2.040648743, 7.456930328],
    [20.098437988, -2.036058899, 7.456930328],
    [20.096472656, -2.025573059, 7.455947662],
    [20.095483887, -2.014757629, 7.455294586],
    [20.093848145, -1.992803284, 7.448083282],
    [20.087622559, -1.991820618, 7.450048615],
    [20.049597656, -1.992803284, 7.456930328],
];

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn mesh() -> MeshRecipe {
    let mut ring: Vec<usize> = (0..7).collect();
    // Newell normal of the ring in the given order.
    let mut n = [0.0; 3];
    for i in 0..7 {
        let (a, b) = (RING[i], RING[(i + 1) % 7]);
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    let n = [n[0] / len, n[1] / len, n[2] / len];
    let mut pos: Vec<[f64; 3]> = RING.to_vec();
    let c = {
        let mut c = [0.0; 3];
        for p in RING {
            for k in 0..3 {
                c[k] += p[k] / 7.0;
            }
        }
        c
    };
    // Pyramid apex behind the face (the face's outward normal is `n`).
    let apex = [c[0] - n[0] * 0.02, c[1] - n[1] * 0.02, c[2] - n[2] * 0.02];
    pos.push(apex);
    // Two more points for a tetrahedron on the chord 3-5.
    let m = [
        (RING[3][0] + RING[5][0]) / 2.0,
        (RING[3][1] + RING[5][1]) / 2.0,
        (RING[3][2] + RING[5][2]) / 2.0,
    ];
    let d = sub(RING[5], RING[3]);
    // A direction across the chord, in the face's plane side.
    let side = [
        n[1] * d[2] - n[2] * d[1],
        n[2] * d[0] - n[0] * d[2],
        n[0] * d[1] - n[1] * d[0],
    ];
    let sl = (side[0] * side[0] + side[1] * side[1] + side[2] * side[2]).sqrt();
    let s = [side[0] / sl, side[1] / sl, side[2] / sl];
    pos.push([
        m[0] + s[0] * 0.03 + n[0] * 0.03,
        m[1] + s[1] * 0.03 + n[1] * 0.03,
        m[2] + s[2] * 0.03 + n[2] * 0.03,
    ]);
    pos.push([
        m[0] + s[0] * 0.03 - n[0] * 0.03,
        m[1] + s[1] * 0.03 - n[1] * 0.03,
        m[2] + s[2] * 0.03 - n[2] * 0.03,
    ]);
    // `ring` must wind CCW about `n`; the points were taken as given, so
    // check against the plane normal built from the chosen winding.
    // (Newell on the given order is CCW about `n` by construction.)
    let _ = &mut ring;
    let mut faces: Vec<Vec<usize>> = vec![ring.clone()];
    for i in 0..7 {
        faces.push(vec![(i + 1) % 7, i, 7]);
    }
    // Tetrahedron 3, 5, 8, 9 sharing the chord 3-5; two faces use it.
    faces.push(vec![3, 8, 5]);
    faces.push(vec![3, 5, 9]);
    faces.push(vec![5, 8, 9]);
    faces.push(vec![3, 9, 8]);
    let nf = faces.len();
    MeshRecipe {
        name: "reuse".to_string(),
        positions: pos.iter().map(|p| Point3::new(p[0], p[1], p[2])).collect(),
        faces,
        face_materials: vec![kernel::NO_MATERIAL; nf],
        face_uv_frames: vec![None; nf],
        face_holes: vec![Vec::new(); nf],
        base_material: kernel::NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    }
}

#[test]
fn split_avoids_a_chord_two_other_faces_use() {
    let input = mesh();
    let mut doc = Document::new();
    let scene = ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![ImportNode::Mesh(mesh())],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let (r, _) = doc.ingest(scene, vec![]).unwrap();
    let text = r
        .skipped
        .iter()
        .map(|s| format!("{}: {}", s.name, s.reason))
        .collect::<Vec<_>>()
        .join("; ");
    assert!(r.skipped.is_empty(), "skipped: {text}");
    assert_eq!(r.objects_created, 1);
    assert_eq!(r.watertight, 1);
    assert!(r.faces_split >= 1, "faces_split = {}", r.faces_split);
    let ids = doc.visible_object_ids();
    let obj = doc.object(ids[0]).unwrap();
    assert_eq!(obj.vertices().len(), input.positions.len());
    for (_, v) in obj.vertices().iter() {
        assert!(input.positions.contains(&v.position), "point moved");
    }
}
