//! What the mesh writers put in a file, against what Hew shows.

use std::io::Read;

use kernel::{
    Document, ImageFormat, ImportNode, ImportScene, Material, MeshExtra, MeshRecipe, NodeId,
    Point3, RenderRoot, Rgba8, Texture, Transform, UvFrame, Vec3,
};
use serde_json::Value;

const NONE: u32 = kernel::serialize::NO_MATERIAL;

/// A vertical open quad in the XZ plane, front normal -Y.
fn wall(name: &str, front: u32, back: u32) -> MeshRecipe {
    MeshRecipe {
        name: name.to_string(),
        positions: vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 1.0),
            Point3::new(0.0, 0.0, 1.0),
        ],
        faces: vec![vec![0, 1, 2, 3]],
        face_materials: vec![front],
        face_uv_frames: vec![None],
        face_holes: vec![Vec::new()],
        base_material: NONE,
        tags: Vec::new(),
        extra: MeshExtra {
            face_back_materials: if back == NONE { Vec::new() } else { vec![back] },
            ..Default::default()
        },
    }
}

fn cube(name: &str, material: u32) -> MeshRecipe {
    let p = Point3::new;
    MeshRecipe {
        name: name.to_string(),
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
    }
}

fn doc_of(materials: Vec<Material>, mesh: MeshRecipe) -> Document {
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

fn red() -> Material {
    Material::solid("BackRed", Rgba8::rgb(0xff, 0, 0))
}

fn export(doc: &Document, format: &str) -> Vec<u8> {
    mesh_export::export(doc, format, 0, false, false).expect("export")
}

fn glb(bytes: &[u8]) -> (Value, Vec<u8>) {
    let n = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let json = serde_json::from_slice(&bytes[20..20 + n]).unwrap();
    (json, bytes[20 + n + 8..].to_vec())
}

fn primitives(json: &Value) -> Vec<Value> {
    json["meshes"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|m| m["primitives"].as_array().unwrap().clone())
        .collect()
}

fn floats(json: &Value, bin: &[u8], accessor: &Value, width: usize) -> Vec<f32> {
    let a = &json["accessors"][accessor.as_u64().unwrap() as usize];
    let v = &json["bufferViews"][a["bufferView"].as_u64().unwrap() as usize];
    let off =
        (v["byteOffset"].as_u64().unwrap_or(0) + a["byteOffset"].as_u64().unwrap_or(0)) as usize;
    let n = a["count"].as_u64().unwrap() as usize * width;
    (0..n)
        .map(|i| f32::from_le_bytes(bin[off + i * 4..off + i * 4 + 4].try_into().unwrap()))
        .collect()
}

fn model_xml(bytes: Vec<u8>) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut xml = String::new();
    zip.by_name("3D/3dmodel.model")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

/// The USD layer is stored uncompressed, so its lines are readable in place.
fn usd_lines(bytes: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(bytes)
        .lines()
        .map(|l| l.trim().to_string())
        .collect()
}

// MSH-3: glTF puts v = 0 at the image top, Hew at the image bottom.
#[test]
fn glb_texture_is_upright_on_a_wall() {
    let tex = Material::textured(
        "Tex",
        Rgba8::rgb(255, 255, 255),
        Texture {
            image: b"blob".to_vec(),
            format: ImageFormat::Png,
            world_size: [1.0, 1.0],
        },
    );
    // Upright in Hew: u along the wall, v up it.
    let mut mesh = wall("Wall", 0, NONE);
    mesh.face_uv_frames = vec![Some(UvFrame {
        s: Vec3::new(1.0, 0.0, 0.0),
        t: Vec3::new(0.0, 0.0, 1.0),
        u0: 0.0,
        v0: 0.0,
    })];
    let (json, bin) = glb(&export(&doc_of(vec![tex], mesh), "glb"));
    let attrs = &primitives(&json)[0]["attributes"];
    let pos = floats(&json, &bin, &attrs["POSITION"], 3);
    let uv = floats(&json, &bin, &attrs["TEXCOORD_0"], 2);
    // glTF is Y-up: the second position component is height.
    let v_at = |height: f32| {
        let i = (0..pos.len() / 3)
            .find(|&i| (pos[i * 3 + 1] - height).abs() < 1e-5)
            .expect("vertex at that height");
        uv[i * 2 + 1]
    };
    assert!(
        v_at(1.0) < v_at(0.0),
        "glTF v must decrease going up the wall: top {} bottom {}",
        v_at(1.0),
        v_at(0.0)
    );
}

// MSH-4
#[test]
fn glb_open_surface_is_double_sided() {
    let (json, _) = glb(&export(
        &doc_of(Vec::new(), wall("Wall", NONE, NONE)),
        "glb",
    ));
    for prim in primitives(&json) {
        let material = &json["materials"][prim["material"].as_u64().unwrap_or(u64::MAX) as usize];
        assert_eq!(
            material["doubleSided"],
            Value::Bool(true),
            "open surface primitive with material {material}"
        );
    }
}

// MSH-4
#[test]
fn usdz_open_surface_is_double_sided() {
    let lines = usd_lines(&export(
        &doc_of(Vec::new(), wall("Wall", NONE, NONE)),
        "usdz",
    ));
    let sided: Vec<_> = lines.iter().filter(|l| l.contains("doubleSided")).collect();
    assert_eq!(sided, vec!["uniform bool doubleSided = true"]);
}

// MSH-5
// MSH-5 held: back paint on open surfaces needs a design.
#[ignore]
#[test]
fn glb_keeps_back_paint_of_an_open_surface() {
    let (json, _) = glb(&export(&doc_of(vec![red()], wall("Wall", NONE, 0)), "glb"));
    let painted_red = primitives(&json).iter().any(|p| {
        let m = &json["materials"][p["material"].as_u64().unwrap_or(u64::MAX) as usize];
        m["pbrMetallicRoughness"]["baseColorFactor"] == serde_json::json!([1.0, 0.0, 0.0, 1.0])
    });
    assert!(
        painted_red,
        "no primitive uses the back paint: {}",
        json["materials"]
    );
}

// MSH-5
// MSH-5 held: back paint on open surfaces needs a design.
#[ignore]
#[test]
fn threemf_uses_back_paint_when_the_front_is_unpainted() {
    let xml = model_xml(export(&doc_of(vec![red()], wall("Wall", NONE, 0)), "3mf"));
    assert!(xml.contains("#FF0000"), "back paint missing: {xml}");
}

// MSH-5
// MSH-5 held: back paint on open surfaces needs a design.
#[ignore]
#[test]
fn usdz_keeps_back_paint_of_an_open_surface() {
    let lines = usd_lines(&export(&doc_of(vec![red()], wall("Wall", NONE, 0)), "usdz"));
    let colors: Vec<_> = lines
        .iter()
        .filter(|l| l.contains("diffuseColor"))
        .collect();
    assert!(
        colors.iter().any(|l| l.contains("(1, 0, 0)")),
        "back paint missing: {colors:?}"
    );
}

// MSH-6
#[test]
fn glb_translucent_material_declares_alpha_blending() {
    let glass = Material::solid("Glass", Rgba8::rgba(100, 150, 200, 80));
    let (json, _) = glb(&export(&doc_of(vec![glass], cube("Pane", 0)), "glb"));
    let material = json["materials"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "Glass")
        .expect("Glass material");
    assert_eq!(material["alphaMode"], "BLEND", "{material}");
}

// MSH-7
#[test]
fn threemf_is_well_formed_when_a_name_has_control_characters() {
    let doc = doc_of(Vec::new(), cube("no\u{b}de\u{1}", NONE));
    let xml = model_xml(export(&doc, "3mf"));
    // The XML 1.0 Char production.
    let bad: Vec<char> = xml
        .chars()
        .filter(|&c| c < ' ' && !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    assert!(bad.is_empty(), "characters XML forbids: {bad:?}");
}

// MSH-23
// Ignored: the fix changes the committed golden file, so it needs a ruling first.
#[ignore]
#[test]
fn usdz_materials_travel_with_the_default_prim() {
    let lines = usd_lines(&export(&doc_of(vec![red()], cube("Box", 0)), "usdz"));
    let bindings: Vec<_> = lines
        .iter()
        .filter(|l| l.contains("material:binding"))
        .collect();
    assert!(!bindings.is_empty());
    assert!(
        bindings.iter().all(|l| l.contains("</Root/")),
        "bindings point outside the default prim /Root: {bindings:?}"
    );
}

// MSH-26
#[test]
fn selected_group_names_its_instances_as_a_whole_export_does() {
    let mut doc = doc_of(Vec::new(), cube("", NONE));
    let plain = doc.visible_object_ids()[0];
    let (_, first, _) = doc
        .make_component(&[NodeId::Object(plain)])
        .expect("component");
    let def = doc.instance_def(first).unwrap();
    let (second, _) = doc
        .place_instance(def, Transform::translation(Vec3::new(3.0, 0.0, 0.0)))
        .expect("place");
    doc.set_node_name(NodeId::Instance(first), Some("Leg".into()))
        .unwrap();
    doc.set_node_name(NodeId::Instance(second), Some("Rail".into()))
        .unwrap();
    let (group, _) = doc
        .group_nodes(&[NodeId::Instance(first), NodeId::Instance(second)])
        .expect("group");

    let names = |bytes: Vec<u8>| {
        let mut names: Vec<String> = model_xml(bytes)
            .split("<object ")
            .skip(1)
            .map(|o| {
                let rest = &o[o.find("name=\"").unwrap() + 6..];
                rest[..rest.find('"').unwrap()].to_string()
            })
            .collect();
        names.sort();
        names
    };
    let whole = names(export(&doc, "3mf"));
    assert_eq!(whole, ["Leg", "Rail"]);
    let root = RenderRoot::Occurrence(
        doc.occurrence_at(&[], NodeId::Group(group))
            .expect("group occurrence"),
    );
    let selected = names(
        mesh_export::export_occurrences(&doc, &[root], "3mf", 0, false, false).expect("export"),
    );
    assert_eq!(selected, whole);
}
