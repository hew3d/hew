//! A JPEG the camera recorded on its side: glTF viewers differ in whether
//! they turn it, so a GLB carries the stored pixels unturned by either and
//! texture coordinates that show them as Hew does.

use kernel::{
    Document, ImageFormat, ImportNode, ImportScene, Material, MeshExtra, MeshRecipe, Point3, Rgba8,
    Texture,
};
use serde_json::Value;

/// A header only (no exporter decodes the picture) whose EXIF block
/// records `orientation`.
fn jpeg(orientation: u8, little: bool) -> Vec<u8> {
    let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe1, 0, 34];
    jpeg.extend_from_slice(b"Exif\0\0");
    if little {
        jpeg.extend_from_slice(b"II\x2a\0\x08\0\0\0\x01\0");
        jpeg.extend_from_slice(&[0x12, 0x01, 3, 0, 1, 0, 0, 0, orientation, 0, 0, 0]);
    } else {
        jpeg.extend_from_slice(b"MM\0\x2a\0\0\0\x08\0\x01");
        jpeg.extend_from_slice(&[0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, orientation, 0, 0]);
    }
    jpeg.extend_from_slice(&[0, 0, 0, 0, 0xff, 0xd9]);
    jpeg
}

/// The GLB of a wall painted with `image`: its image bytes, its texture
/// coordinates and the tile size it records.
fn glb_of(image: Vec<u8>) -> (Vec<u8>, Vec<[f32; 2]>, Value) {
    let texture = Texture {
        image,
        format: ImageFormat::Jpeg,
        world_size: [0.5, 0.25],
    };
    let mesh = MeshRecipe {
        name: "Wall".into(),
        positions: vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 1.0),
            Point3::new(0.0, 0.0, 1.0),
        ],
        faces: vec![vec![0, 1, 2, 3]],
        face_materials: vec![0],
        face_uv_frames: vec![None],
        face_holes: vec![Vec::new()],
        base_material: kernel::serialize::NO_MATERIAL,
        tags: Vec::new(),
        extra: MeshExtra::default(),
    };
    let mut doc = Document::new();
    doc.ingest(
        ImportScene {
            materials: vec![Material::textured(
                "Photo",
                Rgba8::rgb(255, 255, 255),
                texture,
            )],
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
        },
        Vec::new(),
    )
    .expect("ingests");
    let bytes = mesh_export::export(&doc, "glb", 0, false, false);
    let bytes = bytes.expect("exports");

    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let json: Value = serde_json::from_slice(&bytes[20..20 + json_len]).unwrap();
    let bin = &bytes[28 + json_len..];
    let view = |i: &Value| {
        let view = &json["bufferViews"][i.as_u64().unwrap() as usize];
        let at = view["byteOffset"].as_u64().unwrap_or(0) as usize;
        bin[at..at + view["byteLength"].as_u64().unwrap() as usize].to_vec()
    };
    let embedded = view(&json["images"][0]["bufferView"]);
    let accessor = &json["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_0"];
    let accessor = &json["accessors"][accessor.as_u64().unwrap() as usize];
    let uvs = view(&accessor["bufferView"])
        .as_chunks::<8>()
        .0
        .iter()
        .map(|c| [0, 4].map(|k| f32::from_le_bytes(c[k..k + 4].try_into().unwrap())))
        .collect();
    let size = json["materials"][0]["extras"]["hewTextureSize"].clone();
    (embedded, uvs, size)
}

#[test]
fn a_turned_jpeg_is_written_unturned_with_turned_coordinates() {
    for little in [false, true] {
        let (_, upright, _) = glb_of(jpeg(1, little));
        for orientation in 1..=8 {
            let (image, uvs, size) = glb_of(jpeg(orientation, little));
            assert_eq!(image, jpeg(1, little), "orientation {orientation}");
            // Where a point of the upright picture (u right, v down) lies in
            // the stored one.
            let stored = |[u, v]: [f32; 2]| match orientation {
                1 => [u, v],
                2 => [1.0 - u, v],
                3 => [1.0 - u, 1.0 - v],
                4 => [u, 1.0 - v],
                5 => [v, u],
                6 => [v, 1.0 - u],
                7 => [1.0 - v, 1.0 - u],
                _ => [1.0 - v, u],
            };
            let want: Vec<_> = upright.iter().map(|&uv| stored(uv)).collect();
            assert_eq!(uvs.len(), want.len());
            for (got, want) in uvs.iter().zip(&want) {
                assert!(
                    (got[0] - want[0]).abs() < 1e-5 && (got[1] - want[1]).abs() < 1e-5,
                    "orientation {orientation}: {uvs:?} wanted {want:?}"
                );
            }
            let want_size = if orientation < 5 {
                serde_json::json!([0.5, 0.25])
            } else {
                serde_json::json!([0.25, 0.5])
            };
            assert_eq!(size, want_size, "orientation {orientation}");
        }
    }
}
