//! Metallic and roughness factors outside 0..=1 are clamped, so an imported
//! material never carries a value that would make a later GLB or USDZ export
//! invalid.

use kernel::Pbr;

/// A minimal glTF: one material with the given factor literals, one triangle.
fn import_pbr(metallic: &str, roughness: &str) -> Option<Pbr> {
    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"material":0}}]}}],"materials":[{{"name":"M","pbrMetallicRoughness":{{"metallicFactor":{metallic},"roughnessFactor":{roughness}}}}}],"accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}}],"bufferViews":[{{"buffer":0,"byteLength":36}}],"buffers":[{{"byteLength":36,"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAA"}}]}}"#
    );
    let mut materials = gltf_import::import(json.as_bytes())
        .expect("the test glTF imports")
        .scene
        .materials;
    assert_eq!(materials.len(), 1);
    materials.remove(0).pbr
}

fn factors(metallic: &str, roughness: &str) -> Option<(f32, f32)> {
    let pbr = import_pbr(metallic, roughness)?;
    assert!(pbr.is_valid(), "{pbr:?}");
    Some((pbr.metallic, pbr.roughness))
}

#[test]
fn out_of_range_factors_are_clamped() {
    assert_eq!(factors("2.5", "-1"), Some((1.0, 0.0)));
    assert_eq!(factors("0.5", "7"), Some((0.5, 1.0)));
    // Clamping onto a plain pair gives a plain material.
    assert_eq!(factors("-3", "4"), None);
}

/// The parser rejects such a number before import sees it, so a non-finite
/// factor cannot reach a material from a file.
#[test]
fn a_factor_too_large_for_a_number_fails_typed() {
    let json = br#"{"asset":{"version":"2.0"},"materials":[{"pbrMetallicRoughness":{"metallicFactor":1e39}}]}"#;
    assert!(matches!(
        gltf_import::import(json),
        Err(gltf_import::GltfError::Parse(_))
    ));
}
