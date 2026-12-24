//! Hew export then import of reflective and translucent materials (D26 and
//! D28 of docs/design/reflective-materials.md in the Hew repository).
//!
//! Lives here, not in `gltf-import`, because only the CLI crate already
//! depends on both `mesh-export` and `gltf-import`; neither of them may take
//! the other as a dependency.
//!
//! A plain material comes back plain. A Mirror (alpha 255, metallic 1,
//! roughness 0) and a Glass (alpha 64, metallic 0, roughness 0) come back
//! reflective with those factors, and Glass keeps its alpha. Color is not
//! asserted: the base-color sRGB round trip is a separate test.

use kernel::{Document, ImportNode, ImportScene, Material, MeshRecipe, Pbr, Point3, Rgba8};

/// A unit-cube mesh recipe (CCW from outside), redeclared here because the
/// fixtures in the crates' own test modules are private.
fn unit_box_mesh(name: &str) -> MeshRecipe {
    let positions = vec![
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(1.0, 1.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
        Point3::new(0.0, 0.0, 1.0),
        Point3::new(1.0, 0.0, 1.0),
        Point3::new(1.0, 1.0, 1.0),
        Point3::new(0.0, 1.0, 1.0),
    ];
    let faces = vec![
        vec![0, 3, 2, 1],
        vec![4, 5, 6, 7],
        vec![0, 1, 5, 4],
        vec![1, 2, 6, 5],
        vec![2, 3, 7, 6],
        vec![3, 0, 4, 7],
    ];
    let face_count = faces.len();
    MeshRecipe {
        name: name.to_string(),
        positions,
        faces,
        face_materials: vec![kernel::serialize::NO_MATERIAL; face_count],
        face_uv_frames: vec![None; face_count],
        face_holes: vec![Vec::new(); face_count],
        base_material: kernel::serialize::NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    }
}

fn with_factors(mut material: Material, metallic: f32, roughness: f32) -> Material {
    material.pbr = Some(Pbr {
        metallic,
        roughness,
        ..Pbr::PLAIN
    });
    material
}

#[test]
fn plain_mirror_and_glass_survive_a_glb_export_and_import() {
    let mut doc = Document::new();
    let mut mesh = unit_box_mesh("Box");
    // Face 0 plain, face 1 Mirror, face 2 Glass; the rest stay default gray.
    mesh.face_materials[0] = 0;
    mesh.face_materials[1] = 1;
    mesh.face_materials[2] = 2;
    let scene = ImportScene {
        materials: vec![
            Material::solid("Plain", Rgba8::rgb(0xc0, 0x40, 0x20)),
            with_factors(
                Material::solid("Mirror", Rgba8::rgb(0xff, 0xff, 0xff)),
                1.0,
                0.0,
            ),
            with_factors(
                Material::solid("Glass", Rgba8::rgba(0xff, 0xff, 0xff, 64)),
                0.0,
                0.0,
            ),
        ],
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
    doc.ingest(scene, Vec::new()).expect("ingest the box");

    let bytes = mesh_export::export_glb(&doc, 0, true, false).expect("the box exports to glb");
    let imported = gltf_import::import(&bytes)
        .expect("Hew's own GLB imports")
        .scene;
    let find = |name: &str| {
        imported
            .materials
            .iter()
            .find(|m| m.name == name)
            .unwrap_or_else(|| panic!("no imported material named {name}"))
    };

    let plain = find("Plain");
    assert!(
        plain.pbr.is_none(),
        "a plain material comes back plain: {:?}",
        plain.pbr
    );
    assert_eq!(plain.color.a, 255, "an opaque material stays opaque");

    let mirror = find("Mirror");
    let mirror_pbr = mirror.pbr.as_ref().expect("a Mirror comes back reflective");
    assert!((mirror_pbr.metallic - 1.0).abs() < 1e-3, "{mirror_pbr:?}");
    assert!(mirror_pbr.roughness.abs() < 1e-3, "{mirror_pbr:?}");
    assert_eq!(mirror.color.a, 255, "a Mirror is opaque");

    let glass = find("Glass");
    let glass_pbr = glass.pbr.as_ref().expect("a Glass comes back reflective");
    assert!(glass_pbr.metallic.abs() < 1e-3, "{glass_pbr:?}");
    assert!(glass_pbr.roughness.abs() < 1e-3, "{glass_pbr:?}");
    assert_eq!(glass.color.a, 64, "Glass keeps its alpha of 64");
}
