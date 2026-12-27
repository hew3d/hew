//! GLB node names for component copies: an unnamed instance's node takes its
//! definition's name, and every node that comes from an instance carries
//! `extras.hew_component` with the (innermost) definition's name. 3MF and
//! USDZ names do not change.

use std::io::Read;

use kernel::{
    DefRecipe, Document, ImportNode, ImportScene, MeshRecipe, NodeId, Point3, RenderRoot,
    Transform, Vec3, serialize::NO_MATERIAL,
};
use mesh_export::{export_3mf, export_glb, export_occurrences, export_usdz};

fn mesh(name: &str, x: f64) -> ImportNode {
    let positions = [
        (0.0, 0.0, 0.0),
        (1.0, 0.0, 0.0),
        (1.0, 1.0, 0.0),
        (0.0, 1.0, 0.0),
        (0.0, 0.0, 1.0),
        (1.0, 0.0, 1.0),
        (1.0, 1.0, 1.0),
        (0.0, 1.0, 1.0),
    ]
    .iter()
    .map(|&(a, b, c)| Point3::new(a + x, b, c))
    .collect();
    let faces = vec![
        vec![0, 3, 2, 1],
        vec![4, 5, 6, 7],
        vec![0, 1, 5, 4],
        vec![1, 2, 6, 5],
        vec![2, 3, 7, 6],
        vec![3, 0, 4, 7],
    ];
    ImportNode::Mesh(MeshRecipe {
        name: name.to_string(),
        positions,
        faces,
        face_materials: vec![NO_MATERIAL; 6],
        face_uv_frames: vec![None; 6],
        face_holes: vec![Vec::new(); 6],
        base_material: NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    })
}

fn instance(def: usize, name: Option<&str>, y: f64) -> ImportNode {
    ImportNode::Instance {
        def,
        pose: Transform::translation(Vec3::new(0.0, y, 0.0)),
        name: name.map(str::to_string),
        tags: Vec::new(),
        hidden: false,
        key: None,
        material: None,
    }
}

fn def(name: &str, children: Vec<ImportNode>) -> DefRecipe {
    DefRecipe {
        name: Some(name.to_string()),
        children,
        locked: false,
    }
}

const KNOB: usize = 0;
const CABINET: usize = 1;
const LEG: usize = 2;
const FRAME: usize = 3;

fn scene(roots: Vec<ImportNode>) -> Document {
    let mut doc = Document::new();
    let scene = ImportScene {
        materials: Vec::new(),
        defs: vec![
            def("Knob", vec![mesh("Grip", 3.0)]),
            def(
                "Cabinet",
                vec![mesh("Side", 0.0), instance(KNOB, None, 0.0)],
            ),
            def("Leg", vec![mesh("Post", 0.0)]),
            def("Frame", vec![mesh("Rail", 0.0), mesh("", 3.0)]),
        ],
        roots,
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

fn everything() -> Document {
    scene(vec![
        instance(LEG, Some("Front leg"), 0.0),
        instance(LEG, None, 3.0),
        instance(FRAME, None, 6.0),
        instance(CABINET, None, 9.0),
        instance(CABINET, Some("Hall"), 12.0),
        mesh("Floor", -5.0),
    ])
}

fn nodes_of(bytes: &[u8]) -> Vec<serde_json::Value> {
    assert_eq!(&bytes[0..4], b"glTF");
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let json: serde_json::Value = serde_json::from_slice(&bytes[20..20 + json_len]).expect("json");
    json["nodes"].as_array().expect("nodes").clone()
}

fn glb_nodes(doc: &Document) -> Vec<serde_json::Value> {
    nodes_of(&export_glb(doc, 0, true, false).expect("export"))
}

fn node<'a>(nodes: &'a [serde_json::Value], name: &str) -> &'a serde_json::Value {
    nodes.iter().find(|n| n["name"] == name).unwrap_or_else(|| {
        let names: Vec<_> = nodes.iter().map(|n| n["name"].clone()).collect();
        panic!("no node named {name:?} among {names:?}")
    })
}

fn assert_component(nodes: &[serde_json::Value], name: &str, component: &str) {
    let n = node(nodes, name);
    assert_eq!(
        n["extras"]["hew_component"], component,
        "extras.hew_component of {name:?}: {n}"
    );
}

#[test]
fn a_named_instance_keeps_its_name_and_gains_its_component() {
    let nodes = glb_nodes(&everything());
    assert_component(&nodes, "Front leg", "Leg");
}

#[test]
fn an_unnamed_instance_takes_its_definition_name() {
    let nodes = glb_nodes(&everything());
    assert_component(&nodes, "Leg", "Leg");
}

#[test]
fn a_multi_member_unnamed_instance_reads_definition_then_member() {
    let nodes = glb_nodes(&everything());
    assert_component(&nodes, "Frame · Rail", "Frame");
    // The unnamed member keeps the ordinal fallback in the member's place.
    let other = nodes
        .iter()
        .find(|n| {
            n["name"]
                .as_str()
                .is_some_and(|s| s.starts_with("Frame · Object "))
        })
        .unwrap_or_else(|| panic!("no \"Frame · Object N\" node: {nodes:?}"));
    assert_eq!(other["extras"]["hew_component"], "Frame", "{other}");
}

#[test]
fn a_nested_leaf_reports_its_innermost_definition() {
    let nodes = glb_nodes(&everything());
    assert_component(&nodes, "Cabinet · Side", "Cabinet");
    assert_component(&nodes, "Cabinet · Grip", "Knob");
    assert_component(&nodes, "Hall · Side", "Cabinet");
    assert_component(&nodes, "Hall · Grip", "Knob");
}

#[test]
fn a_node_from_no_instance_gains_nothing() {
    let nodes = glb_nodes(&everything());
    let floor = node(&nodes, "Floor");
    assert!(floor["extras"].get("hew_component").is_none(), "{floor}");
}

/// A selected group walks a different path from the whole-document export;
/// its instances are named the same way.
#[test]
fn an_unnamed_instance_inside_a_selected_group_takes_its_definition_name() {
    let doc = scene(vec![ImportNode::Group {
        name: "Set".to_string(),
        children: vec![instance(LEG, None, 0.0), mesh("Floor", -5.0)],
        tags: Vec::new(),
        hidden: false,
        locked: false,
        key: None,
    }]);
    let group = doc
        .top_level_nodes()
        .into_iter()
        .find(|n| matches!(n, NodeId::Group(_)))
        .expect("group");
    let root = RenderRoot::Occurrence(doc.occurrence_at(&[], group).expect("occurrence"));
    let bytes = export_occurrences(&doc, &[root], "glb", 0, true, false).expect("export");
    let nodes = nodes_of(&bytes);
    assert_component(&nodes, "Leg", "Leg");
    let floor = node(&nodes, "Floor");
    assert!(floor["extras"].get("hew_component").is_none(), "{floor}");
}

#[test]
fn threemf_and_usdz_names_do_not_change() {
    let doc = everything();
    let threemf = export_3mf(&doc, 0, true, false).expect("3mf");
    let mut model = String::new();
    zip::ZipArchive::new(std::io::Cursor::new(threemf))
        .expect("zip")
        .by_name("3D/3dmodel.model")
        .expect("model part")
        .read_to_string(&mut model)
        .expect("utf-8");
    for name in [
        "Front leg",
        "Post",
        "Rail",
        "Side",
        "Grip",
        "Floor",
        "Hall · Side",
    ] {
        assert!(
            model.contains(&format!("name=\"{name}\"")),
            "3MF lost {name:?}"
        );
    }
    for name in ["Leg", "Frame · Rail", "Cabinet · Side"] {
        assert!(
            !model.contains(&format!("name=\"{name}\"")),
            "3MF renamed to {name:?}"
        );
    }

    // USDZ is a stored (uncompressed) zip, so its text is in the bytes.
    let usdz = export_usdz(&doc, 0, true, false).expect("usdz");
    let text = String::from_utf8_lossy(&usdz);
    assert!(text.contains("Post"), "USDZ lost the member name");
    for added in ["hew_component", "Cabinet", "Frame"] {
        assert!(!text.contains(added), "USDZ gained {added:?}");
    }
}
