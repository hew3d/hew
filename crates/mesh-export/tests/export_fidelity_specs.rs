//! Cases around sidedness, textures and names that the mesh writers have to
//! get right together.

use std::io::{Cursor, Read};

use kernel::{
    Document, ImageFormat, ImportNode, ImportScene, Material, MeshRecipe, NodeId, Point3,
    RenderRoot, Rgba8, Texture, Transform, Vec3,
};
use serde_json::Value;

const NONE: u32 = kernel::serialize::NO_MATERIAL;

fn recipe(name: &str, positions: &[[f64; 3]], faces: Vec<Vec<usize>>, material: u32) -> MeshRecipe {
    let n = faces.len();
    MeshRecipe {
        name: name.to_string(),
        positions: positions
            .iter()
            .map(|&[x, y, z]| Point3::new(x, y, z))
            .collect(),
        faces,
        face_materials: vec![material; n],
        face_uv_frames: vec![None; n],
        face_holes: vec![Vec::new(); n],
        base_material: NONE,
        tags: Vec::new(),
        extra: Default::default(),
    }
}

fn cube(name: &str, x: f64, material: u32) -> MeshRecipe {
    let corners = [
        [x, 0., 0.],
        [x + 1., 0., 0.],
        [x + 1., 1., 0.],
        [x, 1., 0.],
        [x, 0., 1.],
        [x + 1., 0., 1.],
        [x + 1., 1., 1.],
        [x, 1., 1.],
    ];
    let faces = vec![
        vec![0, 3, 2, 1],
        vec![4, 5, 6, 7],
        vec![0, 1, 5, 4],
        vec![1, 2, 6, 5],
        vec![2, 3, 7, 6],
        vec![3, 0, 4, 7],
    ];
    recipe(name, &corners, faces, material)
}

fn wall(name: &str, material: u32) -> MeshRecipe {
    let corners = [[0., 5., 0.], [1., 5., 0.], [1., 5., 1.], [0., 5., 1.]];
    recipe(name, &corners, vec![vec![0, 1, 2, 3]], material)
}

fn doc_of(materials: Vec<Material>, meshes: Vec<MeshRecipe>) -> Document {
    let mut doc = Document::new();
    let scene = ImportScene {
        materials,
        defs: Vec::new(),
        roots: meshes.into_iter().map(ImportNode::Mesh).collect(),
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    doc.ingest(scene, Vec::new()).expect("ingest");
    doc
}

fn tiles() -> Material {
    Material::textured(
        "Tiles",
        Rgba8::rgb(255, 255, 255),
        Texture {
            image: b"blob".to_vec(),
            format: ImageFormat::Png,
            world_size: [0.3, 0.7],
        },
    )
}

fn export(doc: &Document, format: &str) -> Vec<u8> {
    mesh_export::export(doc, format, 0, false, false).expect("export")
}

fn glb_json(doc: &Document) -> Value {
    let bytes = export(doc, "glb");
    let n = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    serde_json::from_slice(&bytes[20..20 + n]).unwrap()
}

fn part_names(bytes: Vec<u8>) -> Vec<String> {
    let mut xml = String::new();
    zip::ZipArchive::new(Cursor::new(bytes))
        .unwrap()
        .by_name("3D/3dmodel.model")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    let mut names: Vec<String> = xml
        .split("<object ")
        .skip(1)
        .map(|o| {
            let rest = &o[o.find("name=\"").unwrap() + 6..];
            rest[..rest.find('"').unwrap()].to_string()
        })
        .collect();
    names.sort();
    names
}

/// A material shared by a solid and an open surface is double-sided only on
/// the open one, and its image is stored once.
#[test]
fn a_texture_on_a_solid_and_an_open_surface_is_embedded_once() {
    let json = glb_json(&doc_of(
        vec![tiles()],
        vec![cube("Box", 0., 0), wall("Wall", 0)],
    ));
    let sided = |mesh: &str| {
        let mesh = json["meshes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["name"] == mesh)
            .unwrap();
        let material = mesh["primitives"][0]["material"].as_u64().unwrap() as usize;
        assert_eq!(json["materials"][material]["name"], "Tiles");
        json["materials"][material]["doubleSided"] == Value::Bool(true)
    };
    assert!(!sided("Box"));
    assert!(sided("Wall"));
    assert_eq!(json["images"].as_array().unwrap().len(), 1);
    assert_eq!(json["textures"].as_array().unwrap().len(), 1);
}

/// Opaque, single-sided materials carry neither flag.
#[test]
fn a_solid_opaque_material_carries_no_blend_or_sidedness() {
    let red = Material::solid("Red", Rgba8::rgb(255, 0, 0));
    let json = glb_json(&doc_of(vec![red], vec![cube("Box", 0., 0)]));
    for material in json["materials"].as_array().unwrap() {
        assert!(material.get("alphaMode").is_none(), "{material}");
        assert!(material.get("doubleSided").is_none(), "{material}");
        assert!(material.get("extras").is_none(), "{material}");
    }
}

/// Characters neither format can hold are replaced, and the ones XML can
/// only hold as references are written that way.
#[test]
fn names_with_control_characters_stay_readable() {
    let doc = doc_of(Vec::new(), vec![cube("a\u{b}b\tc\u{ffff}d", 0., NONE)]);
    assert_eq!(
        part_names(export(&doc, "3mf")),
        ["a\u{fffd}b&#9;c\u{fffd}d"]
    );
    let usdz = String::from_utf8_lossy(&export(&doc, "usdz")).into_owned();
    assert!(usdz.contains("displayName = \"a\u{fffd}b\\tc\u{fffd}d\""));
}

/// In a selected group, an instance of several parts qualifies each part's
/// name, an instance nested in it does not replace its name, and a loose
/// object keeps its own: the names a whole-document export gives.
#[test]
fn a_selected_group_names_nested_and_multi_part_instances_as_the_whole_does() {
    let mut doc = doc_of(
        Vec::new(),
        vec![
            cube("Seat", 0., NONE),
            cube("Pin", 2., NONE),
            cube("Loose", 4., NONE),
        ],
    );
    let object = |doc: &Document, name: &str| {
        let id = *doc
            .visible_object_ids()
            .iter()
            .find(|&&o| doc.object_name(o) == Some(name))
            .unwrap();
        NodeId::Object(id)
    };
    let (seat, pin, loose) = (
        object(&doc, "Seat"),
        object(&doc, "Pin"),
        object(&doc, "Loose"),
    );
    let (_, inner, _) = doc.make_component(&[pin]).expect("inner");
    doc.set_node_name(NodeId::Instance(inner), Some("Inner".into()))
        .unwrap();
    let (def, chair, _) = doc
        .make_component(&[seat, NodeId::Instance(inner)])
        .expect("outer");
    doc.set_node_name(NodeId::Instance(chair), Some("Chair".into()))
        .unwrap();
    let (second, _) = doc
        .place_instance(def, Transform::translation(Vec3::new(0., 3., 0.)))
        .expect("place");
    doc.set_node_name(NodeId::Instance(second), Some("Chair 2".into()))
        .unwrap();
    let (group, _) = doc
        .group_nodes(&[NodeId::Instance(chair), NodeId::Instance(second), loose])
        .expect("group");

    let whole = part_names(export(&doc, "3mf"));
    assert_eq!(
        whole,
        [
            "Chair 2 · Pin",
            "Chair 2 · Seat",
            "Chair · Pin",
            "Chair · Seat",
            "Loose"
        ]
    );
    let root = RenderRoot::Occurrence(doc.occurrence_at(&[], NodeId::Group(group)).unwrap());
    let selected =
        mesh_export::export_occurrences(&doc, &[root], "3mf", 0, false, false).expect("export");
    assert_eq!(part_names(selected), whole);
}
