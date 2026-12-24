//! A textured model through the real GLB writer and reader, and the same
//! model as the releases that wrote texture `v` from the bottom edge stored
//! it.

use kernel::{
    Document, ImageFormat, ImportNode, ImportScene, Material, MeshRecipe, Point3, Rgba8, Texture,
    UvFrame, Vec3,
};
use serde_json::Value;

const NONE: u32 = kernel::serialize::NO_MATERIAL;

/// A unit box, painted with a texture of the given tile size if there is one.
fn unit_box(world_size: Option<[f64; 2]>) -> Document {
    let mut positions = Vec::new();
    for z in [0., 1.] {
        for [x, y] in [[0., 0.], [1., 0.], [1., 1.], [0., 1.]] {
            positions.push(Point3::new(x, y, z));
        }
    }
    // On the walls, v goes up the wall, one image to a tile.
    let upright = world_size.map(|[w, h]| {
        UvFrame::new(
            Vec3::new(1.0 / w, 1.0 / w, 0.0),
            Vec3::new(0.0, 0.0, 1.0 / h),
            0.0,
            0.0,
        )
    });
    let mesh = MeshRecipe {
        name: "Box".to_string(),
        positions,
        faces: vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ],
        face_materials: vec![if world_size.is_some() { 0 } else { NONE }; 6],
        face_uv_frames: vec![None, None, upright, upright, upright, upright],
        face_holes: vec![Vec::new(); 6],
        base_material: NONE,
        tags: Vec::new(),
        extra: Default::default(),
    };
    ingest(ImportScene {
        materials: world_size
            .map(|world_size| {
                let texture = Texture {
                    image: b"blob".to_vec(),
                    format: ImageFormat::Png,
                    world_size,
                };
                Material::textured("Tiles", Rgba8::rgb(128, 188, 64), texture)
            })
            .into_iter()
            .collect(),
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
    })
}

fn ingest(scene: ImportScene) -> Document {
    let mut doc = Document::new();
    doc.ingest(scene, Vec::new()).expect("ingest");
    doc
}

fn import(glb: &[u8]) -> Document {
    ingest(gltf_import::import(glb).expect("import").scene)
}

fn export(doc: &Document) -> Vec<u8> {
    mesh_export::export(doc, "glb", 0, false, false).expect("export")
}

fn u32_at(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

fn json(glb: &[u8]) -> Value {
    serde_json::from_slice(&glb[20..20 + u32_at(glb, 12)]).unwrap()
}

/// `glb` as a released Hew wrote it: the bare generator, no tile size, and
/// `v` up from the image's bottom edge.
fn as_released(glb: &[u8]) -> Vec<u8> {
    let mut doc = json(glb);
    let mut bin = glb[28 + u32_at(glb, 12)..].to_vec();
    doc["asset"]["generator"] = "Hew 1.5.2".into();
    for material in doc["materials"].as_array_mut().unwrap() {
        material.as_object_mut().unwrap().remove("extras");
    }
    for accessor in doc["accessors"].as_array().unwrap() {
        if accessor["type"] != "VEC2" {
            continue;
        }
        let view = &doc["bufferViews"][accessor["bufferView"].as_u64().unwrap() as usize];
        let start = view["byteOffset"].as_u64().unwrap() as usize;
        for i in 0..accessor["count"].as_u64().unwrap() as usize {
            let at = start + i * 8 + 4;
            let v = f32::from_le_bytes(bin[at..at + 4].try_into().unwrap());
            bin[at..at + 4].copy_from_slice(&(1.0 - v).to_le_bytes());
        }
    }
    let mut text = serde_json::to_vec(&doc).unwrap();
    text.resize(text.len().next_multiple_of(4), b' ');
    let mut out = b"glTF".to_vec();
    out.extend(2u32.to_le_bytes());
    out.extend(((28 + text.len() + bin.len()) as u32).to_le_bytes());
    out.extend((text.len() as u32).to_le_bytes());
    out.extend(b"JSON");
    out.extend(text);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(bin);
    out
}

/// Every wall's `v` at its foot and head, and the material color.
fn walls(doc: &Document) -> (Vec<[f64; 2]>, Rgba8) {
    let object = doc.object(doc.visible_object_ids()[0]).unwrap();
    let walls = object
        .faces()
        .values()
        .filter(|f| f.plane.normal().z.abs() < 0.5)
        .map(|f| {
            let frame = f.uv_frame.expect("texture coordinates");
            [0.0, 1.0].map(|z| frame.apply(Point3::new(0.0, 0.0, z))[1])
        })
        .collect();
    let color = doc
        .materials()
        .iter()
        .find(|(_, m)| m.name == "Tiles")
        .expect("Tiles")
        .1
        .color;
    (walls, color)
}

#[test]
fn current_and_released_glbs_both_come_back_upright() {
    for size in [[1.0, 1.0], [0.25, 0.5]] {
        let glb = export(&unit_box(Some(size)));
        assert_ne!(
            json(&glb)["asset"]["generator"],
            format!("Hew {}", env!("CARGO_PKG_VERSION")),
            "a new file must not carry the released writer's generator"
        );
        for (writer, bytes) in [("current", glb.clone()), ("released", as_released(&glb))] {
            let (walls, color) = walls(&import(&bytes));
            assert_eq!(color, Rgba8::rgb(128, 188, 64), "{writer} {size:?}");
            assert_eq!(walls.len(), 4, "{writer} {size:?}");
            for v in walls {
                assert!(
                    v[0].abs() < 1e-5 && (v[1] - 1.0 / size[1]).abs() < 1e-5,
                    "{writer} {size:?}: v runs from 0 at the foot to {} at the head, got {v:?}",
                    1.0 / size[1]
                );
            }
        }
    }
}

/// The generator tells the writers apart even in a file with no texture.
#[test]
fn every_new_glb_is_marked() {
    let generator = json(&export(&unit_box(None)))["asset"]["generator"].clone();
    let expected = format!("Hew {} (texture v from top)", env!("CARGO_PKG_VERSION"));
    assert_eq!(generator, Value::from(expected));
}
