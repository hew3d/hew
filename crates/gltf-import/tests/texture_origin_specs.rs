//! Which way up a texture is read, by who wrote the file, and which
//! materials a recorded tile size keeps apart.

use gltf_import::GltfScene;
use kernel::{Document, Point3, Rgba8};

/// The generator the current writer gives.
const CURRENT: &str = "Hew 1.6.0 (texture v from top)";

fn glb(json: &str, bin: &[u8]) -> Vec<u8> {
    let mut json = json.as_bytes().to_vec();
    json.resize(json.len().next_multiple_of(4), b' ');
    let mut bin = bin.to_vec();
    bin.resize(bin.len().next_multiple_of(4), 0);
    let mut out = b"glTF".to_vec();
    out.extend(2u32.to_le_bytes());
    out.extend(((28 + json.len() + bin.len()) as u32).to_le_bytes());
    out.extend((json.len() as u32).to_le_bytes());
    out.extend(b"JSON");
    out.extend(json);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(bin);
    out
}

/// A GLB laid out as Hew's writer does: one wall 1 m square, standing up,
/// with the given `v` along its bottom and top edges.
fn wall(generator: Option<&str>, v_bottom: f32, v_top: f32) -> Vec<u8> {
    let positions: [f32; 12] = [0., 0., 0., 1., 0., 0., 1., 1., 0., 0., 1., 0.];
    let uvs = [0., v_bottom, 1., v_bottom, 1., v_top, 0., v_top];
    let mut bin: Vec<u8> = Vec::new();
    bin.extend(positions.iter().flat_map(|x| x.to_le_bytes()));
    bin.extend(uvs.iter().flat_map(|x| x.to_le_bytes()));
    bin.extend([0u32, 1, 2, 0, 2, 3].iter().flat_map(|x| x.to_le_bytes()));
    bin.extend(b"blob");
    let generator = generator.map_or(String::new(), |g| format!(r#","generator":"{g}""#));
    let json = format!(
        r#"{{"asset":{{"version":"2.0"{generator}}},"scene":0,"scenes":[{{"nodes":[0]}}],
"nodes":[{{"name":"Wall","mesh":0}}],
"meshes":[{{"name":"Wall","primitives":[{{"attributes":{{"POSITION":0,"TEXCOORD_0":1}},"indices":2,"material":0}}]}}],
"materials":[{{"name":"Tiles","pbrMetallicRoughness":{{"baseColorFactor":[0.2158605,0.5028865,0.05126946,1.0],
"metallicFactor":0.0,"roughnessFactor":0.8,"baseColorTexture":{{"index":0}}}}}}],
"accessors":[
{{"bufferView":0,"byteOffset":0,"componentType":5126,"count":4,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}},
{{"bufferView":1,"byteOffset":0,"componentType":5126,"count":4,"type":"VEC2"}},
{{"bufferView":2,"byteOffset":0,"componentType":5125,"count":6,"type":"SCALAR"}}],
"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":48}},{{"buffer":0,"byteOffset":48,"byteLength":32}},
{{"buffer":0,"byteOffset":80,"byteLength":24}},{{"buffer":0,"byteOffset":104,"byteLength":4}}],
"buffers":[{{"byteLength":{}}}],
"images":[{{"bufferView":3,"mimeType":"image/png"}}],"textures":[{{"source":0,"sampler":0}}],"samplers":[{{}}]}}"#,
        bin.len()
    );
    glb(&json, &bin)
}

/// Hew's `v` at the wall's bottom and top edges, and the material color.
fn read(bytes: &[u8]) -> ([f64; 2], Rgba8) {
    let GltfScene { scene, missing, .. } = gltf_import::import(bytes).expect("import");
    let color = scene.materials[0].color;
    let mut doc = Document::new();
    doc.ingest(scene, missing).expect("ingest");
    let object = doc.object(doc.visible_object_ids()[0]).unwrap();
    let face = object.faces().values().next().unwrap();
    let frame = face.uv_frame.expect("texture coordinates");
    let v = [0.0, 1.0].map(|z| frame.apply(Point3::new(0.0, 0.0, z))[1]);
    (v, color)
}

fn assert_reads(generator: Option<&str>, v_bottom: f32, v_top: f32) {
    let (v, color) = read(&wall(generator, v_bottom, v_top));
    assert!(
        v[0].abs() < 1e-6 && (v[1] - 1.0).abs() < 1e-6,
        "{generator:?}: Hew v is 0 at the image's bottom edge and 1 at its top, got {v:?}"
    );
    assert_eq!(color, Rgba8::rgb(128, 188, 64), "{generator:?}");
}

/// Released writers stored Hew's `v`, 0 at the bottom, as it was.
#[test]
fn a_file_from_a_released_writer_stays_upright() {
    for generator in ["Hew 0.6.0", "Hew 1.5.2", "Hew 1.6.0-pre.7"] {
        assert_reads(Some(generator), 0.0, 1.0);
    }
}

/// The spec puts `v` 0 at the image's top edge. The last names only resemble
/// Hew's.
#[test]
fn a_current_or_third_party_file_is_read_as_the_spec_says() {
    for generator in [
        None,
        Some(CURRENT),
        Some("Khronos glTF Blender I/O v5.0.21"),
        Some("THREE.GLTFExporter r184"),
        Some("Hew"),
        Some("Hew "),
        Some("Hewn 1.0"),
        Some("Hew Tools 1.0"),
        Some("Hew 1.5.2 via OtherTool"),
    ] {
        assert_reads(generator, 1.0, 0.0);
    }
}

/// A tile size on materials without a texture means nothing, so it must not
/// keep two equal materials apart; on textured ones it does.
#[test]
fn a_tile_size_separates_only_textured_materials() {
    let materials = |texture: &str| {
        let one = |name: &str, size: &str| {
            format!(
                r#"{{"name":"{name}","pbrMetallicRoughness":{{"baseColorFactor":[1,0,0,1]{texture}}},"extras":{{"hewTextureSize":{size}}}}}"#
            )
        };
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scenes":[{{"nodes":[]}}],"scene":0,
"images":[{{"uri":"data:image/png;base64,YmxvYg==","mimeType":"image/png"}}],"textures":[{{"source":0}}],
"materials":[{},{}]}}"#,
            one("A", "[0.3,0.3]"),
            one("B", "[0.7,0.7]"),
        );
        gltf_import::import(json.as_bytes())
            .expect("import")
            .scene
            .materials
            .len()
    };
    assert_eq!(materials(""), 1);
    assert_eq!(materials(r#","baseColorTexture":{"index":0}"#), 2);
}
