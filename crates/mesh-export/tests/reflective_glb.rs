//! GLB export of reflective and translucent materials (decision D26 of
//! docs/design/reflective-materials.md, in the Hew repository).
//!
//! A reflective material (a palette material whose `pbr` is set) writes its
//! real metallic and roughness factors. A plain material keeps `0.0` and
//! `0.8`. A material whose alpha is below 255 writes `"alphaMode": "BLEND"`,
//! plain or not; every other material writes no `alphaMode`. A model with
//! only opaque plain materials must stay byte-identical to the golden
//! captured before the D26 change.
//!
//! Regenerate the golden only on purpose (a version bump changes the asset
//! generator string, or a deliberate spec change):
//!
//! ```sh
//! REGENERATE_GOLDEN=1 cargo test -p mesh-export --test reflective_glb
//! ```

use std::path::PathBuf;

use kernel::{
    Document, ImportNode, ImportScene, Material, MeshRecipe, Pbr, Point3, Rgba8,
    serialize::NO_MATERIAL,
};
use mesh_export::export_glb;

/// A unit-cube mesh recipe, CCW from outside. Same shape as the fixture in
/// `usdz_golden.rs`, redeclared because the in-crate helpers are private.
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
        face_materials: vec![NO_MATERIAL; face_count],
        face_uv_frames: vec![None; face_count],
        face_holes: vec![Vec::new(); face_count],
        base_material: NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    }
}

/// A box with the given palette and `(face, palette index)` paintings; every
/// other face is unpainted and falls back to the default gray.
fn box_document(materials: Vec<Material>, painted: &[(usize, u32)]) -> Document {
    let mut doc = Document::new();
    let mut mesh = unit_box_mesh("Box");
    for &(face, material) in painted {
        mesh.face_materials[face] = material;
    }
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
    doc.ingest(scene, Vec::new()).expect("ingest a box");
    doc
}

/// A palette material with physically based factors set and no maps.
fn with_factors(mut material: Material, metallic: f32, roughness: f32) -> Material {
    material.pbr = Some(Pbr {
        metallic,
        roughness,
        ..Pbr::PLAIN
    });
    material
}

/// Splits a GLB into its JSON chunk and BIN chunk (the container headers are
/// read by hand, not through a glTF library).
fn glb_json(bytes: &[u8]) -> serde_json::Value {
    assert_eq!(&bytes[0..4], b"glTF", "GLB magic");
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    assert_eq!(&bytes[16..20], b"JSON");
    serde_json::from_slice(&bytes[20..20 + json_len]).expect("valid JSON chunk")
}

/// The glTF material with this name. A missing name fails loudly with the
/// whole JSON in the message.
fn gltf_material<'a>(json: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
    json["materials"]
        .as_array()
        .expect("materials array")
        .iter()
        .find(|m| m["name"] == name)
        .unwrap_or_else(|| panic!("no glTF material named {name}: {json}"))
}

/// `(metallicFactor, roughnessFactor)` as written. Both must be present; the
/// writer always states them.
fn factors(material: &serde_json::Value) -> (f64, f64) {
    let pbr = &material["pbrMetallicRoughness"];
    (
        pbr["metallicFactor"]
            .as_f64()
            .expect("metallicFactor is written"),
        pbr["roughnessFactor"]
            .as_f64()
            .expect("roughnessFactor is written"),
    )
}

fn assert_factors(material: &serde_json::Value, metallic: f64, roughness: f64) {
    let (m, r) = factors(material);
    assert!(
        (m - metallic).abs() < 1e-4,
        "metallicFactor {m} != {metallic}: {material}"
    );
    assert!(
        (r - roughness).abs() < 1e-4,
        "roughnessFactor {r} != {roughness}: {material}"
    );
}

/// A reflective opaque material writes its metallic 1.0 and roughness 0.0,
/// with no `alphaMode` (only translucent materials carry one).
#[test]
fn export_glb_reflective_material_writes_its_metallic_and_roughness() {
    let mirror = with_factors(
        Material::solid("Mirror", Rgba8::rgb(0xff, 0xff, 0xff)),
        1.0,
        0.0,
    );
    let doc = box_document(vec![mirror], &[(0, 0)]);
    let bytes = export_glb(&doc, 0, true, false).expect("a mirror box exports to glb");
    let json = glb_json(&bytes);

    let mirror = gltf_material(&json, "Mirror");
    assert_factors(mirror, 1.0, 0.0);
    assert!(
        mirror.get("alphaMode").is_none(),
        "an opaque material writes no alphaMode: {mirror}"
    );
}

/// A plain material keeps the metallic 0.0 and roughness 0.8 Hew has always
/// written, and an opaque one writes no `alphaMode`.
#[test]
fn export_glb_plain_material_keeps_metallic_zero_and_roughness_point_eight() {
    let red = Material::solid("Red", Rgba8::rgb(0xff, 0x00, 0x00));
    let doc = box_document(vec![red], &[(0, 0)]);
    let bytes = export_glb(&doc, 0, true, false).expect("a red box exports to glb");
    let json = glb_json(&bytes);

    let red = gltf_material(&json, "Red");
    assert_factors(red, 0.0, 0.8);
    assert!(
        red.get("alphaMode").is_none(),
        "an opaque plain material writes no alphaMode: {red}"
    );
}

/// A translucent plain material (alpha 128) writes `"alphaMode": "BLEND"`
/// and keeps the plain factors.
#[test]
fn export_glb_translucent_plain_material_writes_blend_with_plain_factors() {
    let tint = Material::solid("Tint", Rgba8::rgba(0x20, 0x80, 0xc0, 128));
    let doc = box_document(vec![tint], &[(0, 0)]);
    let bytes = export_glb(&doc, 0, true, false).expect("a tinted box exports to glb");
    let json = glb_json(&bytes);

    let tint = gltf_material(&json, "Tint");
    assert_eq!(tint["alphaMode"], "BLEND", "alpha below 255 blends: {tint}");
    assert_factors(tint, 0.0, 0.8);
}

/// A glass-like material (alpha 64, metallic 0, roughness 0) writes BLEND and
/// its real factors together.
#[test]
fn export_glb_translucent_reflective_material_writes_blend_and_its_factors() {
    let glass = with_factors(
        Material::solid("Glass", Rgba8::rgba(0xff, 0xff, 0xff, 64)),
        0.0,
        0.0,
    );
    let doc = box_document(vec![glass], &[(0, 0)]);
    let bytes = export_glb(&doc, 0, true, false).expect("a glass box exports to glb");
    let json = glb_json(&bytes);

    let glass = gltf_material(&json, "Glass");
    assert_eq!(glass["alphaMode"], "BLEND", "alpha 64 blends: {glass}");
    assert_factors(glass, 0.0, 0.0);
}

/// Pins D26's byte-identity clause: a model with only opaque plain materials
/// exports exactly the bytes it exported before the reflective-materials
/// change. The golden was captured from the pre-change writer.
#[test]
fn export_glb_opaque_plain_model_is_byte_identical_to_the_golden() {
    let red = Material::solid("Red", Rgba8::rgb(0xff, 0x00, 0x00));
    let blue = Material::solid("Blue", Rgba8::rgb(0x00, 0x00, 0xff));
    let doc = box_document(vec![red, blue], &[(0, 0), (1, 1)]);
    let bytes = export_glb(&doc, 0, true, false).expect("a painted box exports to glb");

    let path =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"))
            .join("tests/golden/opaque_plain.glb");
    if std::env::var_os("REGENERATE_GOLDEN").is_some() {
        std::fs::write(&path, &bytes).expect("write golden");
    }
    let golden = std::fs::read(&path).expect("golden present (REGENERATE_GOLDEN=1 writes it)");
    assert!(
        normalize_generator(&bytes) == normalize_generator(&golden),
        "opaque plain GLB drifted from the pre-change golden (outside asset.generator)"
    );
}

/// Rewrites the `asset.generator` value to a fixed string and rebuilds the
/// container, so a crate version bump does not count as drift. Every other
/// byte of the JSON and BIN chunks is kept exactly as written.
fn normalize_generator(bytes: &[u8]) -> Vec<u8> {
    assert_eq!(&bytes[0..4], b"glTF", "GLB magic");
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    assert_eq!(&bytes[16..20], b"JSON");
    let json = std::str::from_utf8(&bytes[20..20 + json_len]).expect("UTF-8 JSON chunk");
    let json = json.trim_end_matches(' ');

    const KEY: &str = "\"generator\":\"";
    let start = json.find(KEY).expect("asset.generator is written") + KEY.len();
    let end = start + json[start..].find('"').expect("generator value closes");
    let json = format!("{}Hew 0.0.0{}", &json[..start], &json[end..]);

    let mut json_bytes = json.into_bytes();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    let rest = &bytes[20 + json_len..];
    let total = 12 + 8 + json_bytes.len() + rest.len();

    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(rest);
    out
}
