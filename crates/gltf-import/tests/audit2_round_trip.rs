//! The reading half of a glTF round trip, against hand-written files that
//! follow the glTF 2.0 conventions.

use kernel::{Document, Rgba8};

fn base64(bytes: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = c
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= c.len() {
                out.push(T[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A unit quad standing in glTF's XY plane (Y up, facing +Z), textured with
/// the image's top edge (v = 0) along the quad's top edge.
fn textured_quad(factor: [f32; 4]) -> Vec<u8> {
    let positions: [f32; 12] = [0., 0., 0., 1., 0., 0., 1., 1., 0., 0., 1., 0.];
    let uvs: [f32; 8] = [0., 1., 1., 1., 1., 0., 0., 0.];
    let indices: [u16; 6] = [0, 1, 2, 0, 2, 3];
    let mut bin = Vec::new();
    bin.extend(positions.iter().flat_map(|v| v.to_le_bytes()));
    bin.extend(uvs.iter().flat_map(|v| v.to_le_bytes()));
    bin.extend(indices.iter().flat_map(|v| v.to_le_bytes()));
    format!(
        r#"{{"asset":{{"version":"2.0"}},
"buffers":[{{"byteLength":{len},"uri":"data:application/octet-stream;base64,{data}"}}],
"bufferViews":[{{"buffer":0,"byteLength":48}},{{"buffer":0,"byteOffset":48,"byteLength":32}},{{"buffer":0,"byteOffset":80,"byteLength":12}}],
"accessors":[
{{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}},
{{"bufferView":1,"componentType":5126,"count":4,"type":"VEC2"}},
{{"bufferView":2,"componentType":5123,"count":6,"type":"SCALAR"}}],
"images":[{{"uri":"data:image/png;base64,YmxvYg==","mimeType":"image/png"}}],
"textures":[{{"source":0}}],
"materials":[{{"name":"Paint","pbrMetallicRoughness":{{"baseColorFactor":{factor:?},"baseColorTexture":{{"index":0}}}}}}],
"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"TEXCOORD_0":1}},"indices":2,"material":0}}]}}],
"nodes":[{{"mesh":0}}],
"scenes":[{{"nodes":[0]}}],"scene":0}}"#,
        len = bin.len(),
        data = base64(&bin),
    )
    .into_bytes()
}

// MSH-1: baseColorFactor is linear; Hew's palette bytes are sRGB.
#[test]
fn a_linear_base_color_is_read_as_its_srgb_bytes() {
    // The linear values of sRGB 128, 188 and 64.
    let scene = gltf_import::import(&textured_quad([0.215_861, 0.502_886, 0.051_269, 1.0]))
        .expect("import")
        .scene;
    assert_eq!(scene.materials[0].color, Rgba8::rgb(128, 188, 64));
}

// MSH-3: glTF v = 0 is the image top, Hew's v = 0 the image bottom.
#[test]
fn an_imported_texture_is_upright() {
    let imported = gltf_import::import(&textured_quad([1.0, 1.0, 1.0, 1.0])).expect("import");
    let mut doc = Document::new();
    doc.ingest(imported.scene, imported.missing)
        .expect("ingest");
    let object = doc.object(doc.visible_object_ids()[0]).unwrap();
    let face = object.faces().values().next().unwrap();
    let frame = face.uv_frame.expect("imported texture coordinates");
    // Up in the file is +Z in Hew.
    let v = |z: f64| frame.apply(kernel::Point3::new(0.0, 0.0, z))[1];
    assert!(
        v(1.0) > v(0.0),
        "Hew v must increase going up: top {} bottom {}",
        v(1.0),
        v(0.0)
    );
}
