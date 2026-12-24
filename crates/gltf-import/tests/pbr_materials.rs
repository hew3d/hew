//! glTF metallic and roughness import (decision D28 of
//! docs/design/reflective-materials.md, in the Hew repository).
//!
//! A material is plain when its two factors are (0, 1), (0, 0.8) or (1, 1),
//! each compared to within 0.001. Any other pair gets `Pbr` carrying both
//! values. The material dedup key includes both factors. A glTF that states
//! no `pbrMetallicRoughness` reads as (1, 1) and so as plain. `alphaMode` is
//! not read, so it is not tested here.

use gltf_import::GltfScene;
use kernel::Material;

/// Cube corners, as in `integration.rs`: 8 vertices, 12 triangles (36
/// indices).
const CORNERS: [[f32; 3]; 8] = [
    [0.0, 0.0, 0.0],
    [1.0, 0.0, 0.0],
    [1.0, 1.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.0, 1.0],
    [1.0, 0.0, 1.0],
    [1.0, 1.0, 1.0],
    [0.0, 1.0, 1.0],
];
const TRIS: [[u32; 3]; 12] = [
    [0, 1, 2],
    [0, 2, 3],
    [4, 5, 6],
    [4, 6, 7],
    [0, 1, 5],
    [0, 5, 4],
    [3, 2, 6],
    [3, 6, 7],
    [0, 3, 7],
    [0, 7, 4],
    [1, 2, 6],
    [1, 6, 5],
];

/// One glTF material's JSON. `pbr` of `None` omits `pbrMetallicRoughness`
/// entirely, so the factors take the glTF defaults (1, 1).
fn material_json(name: &str, pbr: Option<(f32, f32)>) -> String {
    match pbr {
        Some((metallic, roughness)) => format!(
            r#"{{"name":"{name}","pbrMetallicRoughness":{{"baseColorFactor":[0.5,0.25,0.125,1],"metallicFactor":{metallic},"roughnessFactor":{roughness}}}}}"#
        ),
        None => format!(r#"{{"name":"{name}"}}"#),
    }
}

/// Builds a GLB holding the unit cube (one primitive, material 0) and the
/// given materials. The cube is only there so the file has geometry;
/// assertions read the material table.
fn glb_with_materials(materials: &[String]) -> Vec<u8> {
    let mut bin = Vec::new();
    for c in &CORNERS {
        for v in c {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let pos_len = bin.len();
    for t in &TRIS {
        for i in t {
            bin.extend_from_slice(&i.to_le_bytes());
        }
    }
    let idx_len = bin.len() - pos_len;
    let total = bin.len();

    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1,"material":0,"mode":4}}]}}],"materials":[{}],"accessors":[{{"bufferView":0,"componentType":5126,"count":8,"type":"VEC3","min":[0,0,0],"max":[1,1,1]}},{{"bufferView":1,"componentType":5125,"count":36,"type":"SCALAR"}}],"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":{pos_len},"target":34962}},{{"buffer":0,"byteOffset":{pos_len},"byteLength":{idx_len},"target":34963}}],"buffers":[{{"byteLength":{total}}}]}}"#,
        materials.join(",")
    );

    let mut json_bytes = json.into_bytes();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total_len as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin);
    out
}

/// Imports a GLB with the given materials and returns the kernel material
/// table, in order.
fn import_materials(materials: &[String]) -> Vec<Material> {
    let bytes = glb_with_materials(materials);
    let GltfScene { scene, .. } = gltf_import::import(&bytes).expect("the test GLB imports");
    scene.materials
}

/// Imports one material with the given factors and returns it.
fn import_one(metallic: f32, roughness: f32) -> Material {
    let mut materials = import_materials(&[material_json("M", Some((metallic, roughness)))]);
    assert_eq!(materials.len(), 1, "one glTF material, one kernel material");
    materials.remove(0)
}

fn assert_plain(metallic: f32, roughness: f32) {
    let m = import_one(metallic, roughness);
    assert!(
        m.pbr.is_none(),
        "({metallic}, {roughness}) imports as plain, got {:?}",
        m.pbr
    );
}

fn assert_pbr(metallic: f32, roughness: f32) {
    let m = import_one(metallic, roughness);
    let pbr = m
        .pbr
        .unwrap_or_else(|| panic!("({metallic}, {roughness}) imports with Pbr"));
    assert!(
        (pbr.metallic - metallic).abs() < 1e-3,
        "metallic {} != {metallic}",
        pbr.metallic
    );
    assert!(
        (pbr.roughness - roughness).abs() < 1e-3,
        "roughness {} != {roughness}",
        pbr.roughness
    );
}

/// The three pairs D28 names are plain, and so is a pair within 0.001 of
/// one of them (the tolerance is applied, not an exact compare).
#[test]
fn plain_factor_pairs_import_as_plain_material() {
    for (metallic, roughness) in [(0.0, 1.0), (0.0, 0.8), (1.0, 1.0), (0.0005, 0.7996)] {
        assert_plain(metallic, roughness);
    }
}

/// A glTF that states no `pbrMetallicRoughness` reads as (1, 1), which is
/// plain.
#[test]
fn absent_factors_import_as_plain_material() {
    let materials = import_materials(&[material_json("Bare", None)]);
    assert_eq!(materials.len(), 1);
    assert!(
        materials[0].pbr.is_none(),
        "a material stating neither factor is plain: {:?}",
        materials[0].pbr
    );
}

/// Every other pair imports as `Pbr` carrying both factors, including values
/// just outside the 0.001 tolerance.
#[test]
fn other_factor_pairs_import_with_both_factors() {
    for (metallic, roughness) in [
        (1.0, 0.0),
        (0.0, 0.0),
        (0.5, 0.25),
        (0.0, 0.5),
        (0.0, 0.81),
        (0.01, 1.0),
    ] {
        assert_pbr(metallic, roughness);
    }
}

/// Two glTF materials with the same color and image dedup only when both
/// factors match: a reflective pair does not merge with a different one, nor
/// with a plain one.
#[test]
fn dedup_key_includes_both_factors() {
    let same_pair = import_materials(&[
        material_json("A", Some((1.0, 0.0))),
        material_json("B", Some((1.0, 0.0))),
    ]);
    assert_eq!(
        same_pair.len(),
        1,
        "identical factors and color dedup to one material"
    );

    let different_metallic = import_materials(&[
        material_json("A", Some((1.0, 0.0))),
        material_json("B", Some((0.0, 0.0))),
    ]);
    assert_eq!(
        different_metallic.len(),
        2,
        "same color, different metallic: two materials"
    );

    let reflective_and_plain = import_materials(&[
        material_json("A", Some((1.0, 0.0))),
        material_json("B", Some((0.0, 1.0))),
    ]);
    assert_eq!(
        reflective_and_plain.len(),
        2,
        "a reflective and a plain material of one color stay distinct"
    );
}
