//! The open report carries what Hew changed while opening the file (S14):
//! `hew.doc.open`'s result always has a nested object
//! `"load_notes": {"groups_untangled": n, "items_in_two_groups": n}` (the
//! shape `Scene::load_notes_json` returns), zeros for a clean file.
//!
//! Fixtures copy `crates/kernel/tests/untangle_specs.rs`.

#[path = "../../kernel/tests/common/format_scan.rs"]
mod format_scan;

use api::{Connection, DispatchOutcome, Grant, Registry, Request, RequestId};
use format_scan::{read_zip, write_zip};
use hew_cli::host::CliHost;
use kernel::{DefRecipe, Document, ImportNode, ImportScene, MeshRecipe, Point3};
use serde_json::{Value, json};
use std::path::PathBuf;

fn open(path: &str) -> Value {
    let mut conn = Connection::new(Grant::core(), "t");
    let mut doc = Document::new();
    let mut host = CliHost::new();
    let mut call = |id: i64, method: &str, params: Value| {
        let request = Request {
            jsonrpc: "2.0".to_string(),
            id: Some(RequestId::Number(id)),
            method: method.to_string(),
            params: Some(params),
            document: None,
        };
        match conn.dispatch(&Registry::protocol_1(), &mut doc, &mut host, request) {
            DispatchOutcome::Reply(r) | DispatchOutcome::DryRun(r) => r,
            _ => unreachable!(),
        }
    };
    call(1, "hew.meta.hello", json!({ "protocol": 1 }));
    let r = call(2, "hew.doc.open", json!({ "path": path }));
    assert!(r.error.is_none(), "{:?}", r.error);
    r.result.expect("a result")
}

fn box_recipe(name: &str) -> MeshRecipe {
    let (a, b) = (Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 1.0, 1.0));
    MeshRecipe {
        name: name.to_string(),
        positions: vec![
            Point3::new(a.x, a.y, a.z),
            Point3::new(b.x, a.y, a.z),
            Point3::new(b.x, b.y, a.z),
            Point3::new(a.x, b.y, a.z),
            Point3::new(a.x, a.y, b.z),
            Point3::new(b.x, a.y, b.z),
            Point3::new(b.x, b.y, b.z),
            Point3::new(a.x, b.y, b.z),
        ],
        faces: vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ],
        face_materials: vec![kernel::NO_MATERIAL; 6],
        face_uv_frames: vec![None; 6],
        face_holes: vec![Vec::new(); 6],
        base_material: kernel::NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    }
}

fn group(name: &str, children: Vec<ImportNode>) -> ImportNode {
    ImportNode::Group {
        name: name.into(),
        children,
        tags: Vec::new(),
        hidden: false,
        key: None,
        locked: false,
    }
}

fn chain_bytes() -> Vec<u8> {
    let outer = group(
        "g1",
        vec![group("g0", vec![ImportNode::Mesh(box_recipe("b"))])],
    );
    let scene = ImportScene {
        materials: vec![],
        defs: Vec::<DefRecipe>::new(),
        roots: vec![outer, ImportNode::Mesh(box_recipe("free"))],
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
    doc.ingest(scene, vec![]).unwrap();
    doc.save()
}

fn outer_index(groups: &[Value]) -> usize {
    let listed: Vec<u64> = groups
        .iter()
        .flat_map(|g| g["members"].as_array().unwrap().clone())
        .filter(|m| m["kind"] == "group")
        .map(|m| m["id"].as_u64().unwrap())
        .collect();
    groups
        .iter()
        .position(|g| !listed.contains(&g["id"].as_u64().unwrap()))
        .unwrap()
}

fn edit(bytes: &[u8], f: impl FnOnce(&mut Vec<Value>)) -> Vec<u8> {
    let mut entries = read_zip(bytes).unwrap();
    let m = entries
        .iter_mut()
        .find(|(n, _)| n == "manifest.json")
        .unwrap();
    let mut v: Value = serde_json::from_slice(&m.1).unwrap();
    f(v["groups"].as_array_mut().unwrap());
    m.1 = serde_json::to_vec_pretty(&v).unwrap();
    write_zip(&entries)
}

fn cycle_bytes() -> Vec<u8> {
    edit(&chain_bytes(), |groups| {
        let target = groups[outer_index(groups)]["id"].clone();
        let inner = groups
            .iter()
            .position(|g| {
                g["members"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|m| m["kind"] == "object")
            })
            .unwrap();
        groups[inner]["members"]
            .as_array_mut()
            .unwrap()
            .push(json!({"kind": "group", "id": target}));
    })
}

fn double_bytes() -> Vec<u8> {
    edit(&chain_bytes(), |groups| {
        let obj = groups
            .iter()
            .flat_map(|g| g["members"].as_array().unwrap().clone())
            .find(|m| m["kind"] == "object")
            .unwrap();
        let outer = outer_index(groups);
        groups[outer]["members"].as_array_mut().unwrap().push(obj);
    })
}

fn write(tag: &str, bytes: &[u8]) -> (PathBuf, String) {
    let dir = std::env::temp_dir().join(format!(
        "hew-cli-loadnotes-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("f.hew");
    std::fs::write(&path, bytes).unwrap();
    let s = path.to_str().unwrap().to_string();
    (dir, s)
}

#[test]
fn a_clean_file_reports_zeros() {
    let (dir, path) = write("clean", &chain_bytes());
    let r = open(&path);
    assert_eq!(
        r["load_notes"],
        json!({ "groups_untangled": 0, "items_in_two_groups": 0 }),
        "{r}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_cycle_is_reported_by_open() {
    let (dir, path) = write("cycle", &cycle_bytes());
    let r = open(&path);
    let n = &r["load_notes"];
    assert_eq!(n.as_object().unwrap().len(), 2, "{r}");
    assert!(n["groups_untangled"].as_u64().unwrap() >= 1, "{r}");
    assert_eq!(n["items_in_two_groups"], 0, "{r}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_double_membership_is_reported_by_open() {
    let (dir, path) = write("double", &double_bytes());
    let r = open(&path);
    let n = &r["load_notes"];
    assert_eq!(n.as_object().unwrap().len(), 2, "{r}");
    assert!(n["items_in_two_groups"].as_u64().unwrap() >= 1, "{r}");
    assert_eq!(n["groups_untangled"], 0, "{r}");
    let _ = std::fs::remove_dir_all(dir);
}
