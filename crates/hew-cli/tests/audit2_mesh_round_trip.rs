//! A model exported to GLB and read back by the glTF importer.

use kernel::{
    Document, ImageFormat, ImportNode, ImportScene, Material, MeshRecipe, Point3, Rgba8, Texture,
};

const NONE: u32 = kernel::serialize::NO_MATERIAL;

fn box_doc(materials: Vec<Material>, material: u32) -> Document {
    let p = Point3::new;
    let mesh = MeshRecipe {
        name: "Box".to_string(),
        positions: vec![
            p(0., 0., 0.),
            p(1., 0., 0.),
            p(1., 1., 0.),
            p(0., 1., 0.),
            p(0., 0., 1.),
            p(1., 0., 1.),
            p(1., 1., 1.),
            p(0., 1., 1.),
        ],
        faces: vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ],
        face_materials: vec![material; 6],
        face_uv_frames: vec![None; 6],
        face_holes: vec![Vec::new(); 6],
        base_material: NONE,
        tags: Vec::new(),
        extra: Default::default(),
    };
    let scene = ImportScene {
        materials,
        defs: Vec::new(),
        roots: vec![ImportNode::Mesh(mesh)],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let mut doc = Document::new();
    doc.ingest(scene, Vec::new()).expect("ingest");
    doc
}

fn round_trip(doc: &Document) -> ImportScene {
    let glb = mesh_export::export(doc, "glb", 0, false, false).expect("export");
    gltf_import::import(&glb).expect("import").scene
}

// MSH-12
// Changes how other viewers show unpainted faces; needs a ruling.
#[test]
#[ignore = "changes how other viewers show unpainted faces; needs a ruling"]
fn unpainted_faces_stay_unpainted_through_glb() {
    let scene = round_trip(&box_doc(Vec::new(), NONE));
    let mut back = Document::new();
    back.ingest(scene, Vec::new()).expect("ingest");
    let object = back.object(back.visible_object_ids()[0]).unwrap();
    let painted = object
        .faces()
        .values()
        .filter(|f| f.material.is_some())
        .count();
    assert_eq!(
        (painted, object.default_material().is_some()),
        (0, false),
        "(painted faces, object default) after the round trip"
    );
}

// MSH-21
#[test]
fn texture_tile_size_survives_a_glb_round_trip() {
    let tiles = Material::textured(
        "Tiles",
        Rgba8::rgb(255, 255, 255),
        Texture {
            image: b"blob".to_vec(),
            format: ImageFormat::Png,
            world_size: [0.25, 0.5],
        },
    );
    let scene = round_trip(&box_doc(vec![tiles], 0));
    let material = scene
        .materials
        .iter()
        .find(|m| m.name == "Tiles")
        .expect("Tiles material");
    assert_eq!(
        material.texture.as_ref().expect("texture").world_size,
        [0.25, 0.5]
    );
}
