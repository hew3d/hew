//! Specs for `render_mesh`, the mesh a document's object is drawn with.

use kernel::{
    AttrTarget, AttrValue, Document, EntityRef, ImportNode, ImportScene, ImportSceneExtra,
    MeshExtra, MeshRecipe, ObjectId, Plane, Point3, ShapeError, Vec3,
};
use tessellate::{TessellateError, render_mesh, tessellate, tessellate_smoothed};

fn cube() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let plane = Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).expect("plane");
    let s = doc.add_sketch(plane);
    let c = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    for i in 0..4 {
        let (a, b) = (c[i], c[(i + 1) % 4]);
        doc.sketch_mut(s)
            .expect("live")
            .add_segment(Point3::new(a.0, a.1, 0.0), Point3::new(b.0, b.1, 0.0))
            .expect("segment");
    }
    let regions = doc.extrudable_regions(s).expect("live");
    let id = doc.extrude_region(s, regions[0], 1.0).expect("extrude").0;
    (doc, id)
}

#[test]
fn an_unsmoothed_object_draws_as_its_cage() {
    let (doc, id) = cube();
    let object = doc.object(id).expect("live");
    assert_eq!(
        render_mesh(&doc, id, object),
        tessellate(object, doc.materials())
    );
}

#[test]
fn a_smoothed_object_draws_as_its_surface_at_the_document_level() {
    let (mut doc, id) = cube();
    doc.set_smooth_level(id, 2).expect("smooth");
    let object = doc.object(id).expect("live");
    let drawn = render_mesh(&doc, id, object).expect("mesh");
    assert_eq!(
        Ok(drawn.clone()),
        tessellate_smoothed(object, doc.materials(), 2)
    );
    assert!(!drawn.cage_edge_positions.is_empty());
    assert_ne!(Ok(drawn), tessellate(object, doc.materials()));
}

/// A flat sheet of `side` by `side` square faces.
fn sheet(side: usize) -> (Document, ObjectId) {
    let at = |x: usize, y: usize| y * (side + 1) + x;
    let positions = (0..=side)
        .flat_map(|y| (0..=side).map(move |x| Point3::new(x as f64, y as f64, 0.0)))
        .collect();
    let faces: Vec<Vec<usize>> = (0..side)
        .flat_map(|y| {
            (0..side).map(move |x| vec![at(x, y), at(x + 1, y), at(x + 1, y + 1), at(x, y + 1)])
        })
        .collect();
    let count = faces.len();
    let mesh = MeshRecipe {
        name: "sheet".into(),
        positions,
        faces,
        face_materials: vec![u32::MAX; count],
        face_uv_frames: vec![None; count],
        face_holes: vec![Vec::new(); count],
        base_material: u32::MAX,
        tags: Vec::new(),
        extra: MeshExtra::default(),
    };
    let scene = ImportScene {
        materials: Vec::new(),
        defs: Vec::new(),
        roots: vec![ImportNode::Mesh(mesh)],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        geo: None,
        extra: ImportSceneExtra::default(),
    };
    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, Vec::new()).expect("ingest");
    assert!(report.skipped.is_empty(), "the sheet builds whole");
    let id = doc.visible_object_ids()[0];
    (doc, id)
}

#[test]
fn a_level_the_surface_cannot_be_built_at_draws_the_cage() {
    // 63,504 square faces make 4,064,256 at level 3, over the surface cap.
    // `set_smooth_level` refuses that, but the level is an attribute, and a
    // file or a script can write it directly.
    let (mut doc, id) = sheet(252);
    doc.attr_set(
        AttrTarget::Entity(EntityRef::Object(id)),
        "hew.smooth",
        "level",
        AttrValue::Int(3),
    )
    .expect("attribute");
    assert_eq!(doc.smooth_level(id), 3);
    let object = doc.object(id).expect("live");
    assert_eq!(
        tessellate_smoothed(object, doc.materials(), 3),
        Err(TessellateError::Subdivide(ShapeError::AmountOutOfRange))
    );
    let cage = tessellate(object, doc.materials()).expect("cage");
    assert_eq!(render_mesh(&doc, id, object), Ok(cage));
}
