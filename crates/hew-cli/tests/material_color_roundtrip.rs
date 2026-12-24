//! A material's base color survives a Hew GLB export and import.
//!
//! Lives in the CLI crate for the same reason as
//! `reflective_material_roundtrip.rs`: it is the one crate that depends on
//! both `mesh-export` and `gltf-import`.

use kernel::{Document, ImportNode, ImportScene, Material, MeshRecipe, Point3, Rgba8};

#[test]
#[ignore = "glTF import reads the linear baseColorFactor as sRGB, darkening colors"]
fn base_color_survives_a_glb_export_and_import() {
    let color = Rgba8::rgb(0xc0, 0x80, 0x40);
    let mut doc = Document::new();
    // A tetrahedron: the smallest closed solid.
    let faces = vec![vec![0, 2, 1], vec![0, 1, 3], vec![1, 2, 3], vec![2, 0, 3]];
    let scene = ImportScene {
        materials: vec![Material::solid("Paint", color)],
        defs: Vec::new(),
        roots: vec![ImportNode::Mesh(MeshRecipe {
            name: "Tetrahedron".to_string(),
            positions: vec![
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
                Point3::new(0.0, 0.0, 1.0),
            ],
            face_materials: vec![0; faces.len()],
            face_uv_frames: vec![None; faces.len()],
            face_holes: vec![Vec::new(); faces.len()],
            faces,
            base_material: kernel::serialize::NO_MATERIAL,
            tags: Vec::new(),
            extra: Default::default(),
        })],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    doc.ingest(scene, Vec::new())
        .expect("ingest the tetrahedron");

    let bytes = mesh_export::export_glb(&doc, 0, true, false).expect("export to glb");
    let imported = gltf_import::import(&bytes)
        .expect("Hew's own GLB imports")
        .scene;
    let paint = imported
        .materials
        .iter()
        .find(|m| m.name == "Paint")
        .expect("the material comes back");
    assert_eq!(paint.color, color);
}
