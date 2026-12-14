//! The cause arm of `Document::push_pull_check`: a through push that dies
//! `NonManifoldResult` is labeled `TouchingHolesThrough` only when the
//! boolean refused with `DegenerateContact` AND the sweep meets a wall line.
//!
//! The scene is the opposite-pocket scene of
//! `touching_holes_opposite_pocket_specs.rs` (a square pocket cut from the
//! bottom, a square on the top sharing its rim corner with the pocket's)
//! built as an IMPORTED mesh so a corner can be bent. Unbent, the through
//! push dies `DegenerateContact` with the wall-line witness holding (the
//! control: labeled). With the top bent the push dies for another reason
//! (no boolean cause, witness FALSE) and the label must stay off.
//!
//! LIMIT, recorded in the review results: no scene was found in which the
//! push dies with a cause OTHER than `DegenerateContact` while the witness
//! holds (a witness needs a wall edge exactly along the travel, 1e-9, which
//! a bend that spoils the boolean also spoils; and where the witness holds a
//! real contact is found first). So the mutants "cause widened to any
//! `Some(_)`" and "cause check dropped" are not killed by any scene the
//! public API can build; see the results file.

use kernel::import::{ImportNode, ImportScene, MeshRecipe};
use kernel::{
    Document, DocumentError, FaceId, KernelOp, KernelOpError, ObjectId, Point3, PushPullError, Vec3,
};

use crate::face_arrangement_support;
use face_arrangement_support::*;

fn scene_with_bend(bend: f64) -> (Document, ObjectId, FaceId) {
    let mut pts = vec![
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(2.0, 0.0, 0.0),
        Point3::new(2.0, 2.0, 0.0),
        Point3::new(0.0, 2.0, 0.0),
        Point3::new(0.0, 0.0, 1.0),
        Point3::new(2.0, 0.0, 1.0),
        Point3::new(2.0, 2.0, 1.0),
        Point3::new(0.0, 2.0, 1.0),
        // pocket rim (z 0) and ceiling (z 0.5)
        Point3::new(0.5, 0.8, 0.0),
        Point3::new(0.9, 0.8, 0.0),
        Point3::new(0.9, 1.2, 0.0),
        Point3::new(0.5, 1.2, 0.0),
        Point3::new(0.5, 0.8, 0.5),
        Point3::new(0.9, 0.8, 0.5),
        Point3::new(0.9, 1.2, 0.5),
        Point3::new(0.5, 1.2, 0.5),
    ];
    pts[6].z += bend;
    let faces = vec![
        vec![0, 3, 2, 1],
        vec![4, 5, 6, 7],
        vec![0, 1, 5, 4],
        vec![1, 2, 6, 5],
        vec![2, 3, 7, 6],
        vec![3, 0, 4, 7],
        vec![12, 15, 14, 13],
        vec![8, 12, 13, 9],
        vec![9, 13, 14, 10],
        vec![10, 14, 15, 11],
        vec![11, 15, 12, 8],
    ];
    let count = faces.len();
    let mut face_holes = vec![vec![]; count];
    face_holes[0] = vec![vec![8, 9, 10, 11]];
    let mesh = MeshRecipe {
        name: "pocketed box".into(),
        positions: pts,
        faces,
        face_materials: vec![kernel::serialize::NO_MATERIAL; count],
        face_uv_frames: vec![None; count],
        face_holes,
        base_material: kernel::serialize::NO_MATERIAL,
        tags: vec![],
        extra: Default::default(),
    };
    let scene = ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![ImportNode::Mesh(mesh)],
        guides: vec![],
        tags: vec![],
        camera: None,
        scenes: vec![],
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let mut doc = Document::new();
    doc.ingest(scene, vec![])
        .expect("the pocketed box is taken in");
    let id = doc.visible_object_ids()[0];
    // The top's frame, from the native box of the same size.
    let top = wall_of_box(ground(), 2.0, 2.0, 1.0, |_| Vec3::new(0.0, 0.0, 1.0));
    let seed = {
        let obj = doc.object(id).expect("object");
        *obj.faces()
            .iter()
            .filter(|(_, f)| f.plane.normal().z > 0.9)
            .map(|(k, _)| k)
            .collect::<Vec<_>>()
            .first()
            .expect("the top face")
    };
    // The top's own plane (tilted by the bend): drawn points lie on it.
    let top_plane = doc.object(id).expect("object").faces()[seed].plane;
    let mut w = Wall {
        doc,
        id,
        face: seed,
        plane: top_plane,
        origin: top.origin,
        u: top.u,
        v: top.v,
    };
    // A square on the top whose corner (0.9, 1.2) is the pocket's rim corner.
    let on_top = |x: f64, y: f64| {
        let p = Point3::new(x, y, 1.0);
        let n = top_plane.normal();
        Point3::new(x, y, 1.0 - top_plane.signed_distance(p) / n.z)
    };
    let sq = vec![
        on_top(0.9, 1.2),
        on_top(1.3, 1.2),
        on_top(1.3, 1.6),
        on_top(0.9, 1.6),
    ];
    w.draw_loop(seed, &sq, None).expect("the square draws");
    let centre = on_top(1.1, 1.4);
    let face = {
        let obj = w.doc.object(w.id).expect("object");
        obj.faces()
            .iter()
            .find(|(f, fc)| fc.plane.normal().z > 0.9 && obj.face_contains_point(*f, centre))
            .map(|(f, _)| f)
            .expect("the drawn square's face")
    };
    (w.doc, w.id, face)
}

fn real(doc: &Document, id: ObjectId, face: FaceId, d: f64) -> Option<DocumentError> {
    let mut doc = doc.clone();
    doc.push_pull_through(id, face, d).err()
}

fn plain_non_manifold(e: &DocumentError) -> bool {
    matches!(
        e,
        DocumentError::Op(KernelOpError::PushPull(PushPullError::NonManifoldResult))
    )
}

/// The control: the unbent scene is the touching-holes case, labeled.
#[test]
fn control_the_unbent_scene_is_labeled_touching_holes() {
    let (doc, id, face) = scene_with_bend(0.0);
    for d in [-1.0, -1.5, -5.0] {
        let e = real(&doc, id, face, d).unwrap_or_else(|| panic!("d={d}: the real push committed"));
        assert!(plain_non_manifold(&e), "d={d}: {e:?}");
        assert_eq!(
            doc.push_pull_check(id, face, d),
            Err(PushPullError::TouchingHolesThrough),
            "d={d}"
        );
    }
}

/// Bent by 1e-5 m the same push dies with no boolean cause and the witness
/// false: it must be the plain `NonManifoldResult` (green today; the cause
/// arm itself is pinned by the in-crate test in `document.rs`).
#[test]
fn a_bent_top_through_push_is_not_labeled_touching_holes() {
    let (doc, id, face) = scene_with_bend(1e-5);
    for d in [-1.0, -1.5, -5.0] {
        let e = real(&doc, id, face, d).unwrap_or_else(|| panic!("d={d}: the real push committed"));
        assert!(plain_non_manifold(&e), "d={d}: precondition: {e:?}");
        assert_eq!(
            doc.push_pull_check(id, face, d),
            Err(PushPullError::NonManifoldResult),
            "d={d}"
        );
    }
}

#[allow(dead_code)]
fn _keep(_: KernelOp) {}
