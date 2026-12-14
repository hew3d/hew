//! `Scene::load_notes_json`: what Hew changed while opening the current file
//! (S14). Exactly two keys, `groups_untangled` and `items_in_two_groups`
//! (numbers); session-only: set by load, zero for a clean file, a new
//! document, and after save then reopen. Nothing else is in it.
//!
//! Fixtures copy the pattern of `crates/kernel/tests/untangle_specs.rs`.

use super::*;
// One copy of the shared zip helpers (clippy::duplicate_mod).
use crate::newer_tests::format_scan::{read_zip, write_zip};
use kernel::{DefRecipe, ImportNode, ImportScene, MeshRecipe, Point3};
use serde_json::{Value, json};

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

/// A chain of two groups (g1 holds g0, g0 holds the box) plus a free box.
fn chain_bytes() -> Vec<u8> {
    let inner = group("g0", vec![ImportNode::Mesh(box_recipe("b"))]);
    let outer = group("g1", vec![inner]);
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

fn edit_manifest(bytes: &[u8], edit: impl FnOnce(&mut Vec<Value>)) -> Vec<u8> {
    let mut entries = read_zip(bytes).unwrap();
    let m = entries
        .iter_mut()
        .find(|(n, _)| n == "manifest.json")
        .unwrap();
    let mut v: Value = serde_json::from_slice(&m.1).unwrap();
    edit(v["groups"].as_array_mut().unwrap());
    m.1 = serde_json::to_vec_pretty(&v).unwrap();
    write_zip(&entries)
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
        .expect("outer group")
}

/// The inner group also lists the outer one: a two-group cycle.
fn cycle_bytes() -> Vec<u8> {
    edit_manifest(&chain_bytes(), |groups| {
        let outer = outer_index(groups);
        let target = groups[outer]["id"].clone();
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

/// The outer group also lists the object the inner group lists: one object
/// in two world-side lists, no cycle.
fn double_bytes() -> Vec<u8> {
    edit_manifest(&chain_bytes(), |groups| {
        let obj = groups
            .iter()
            .flat_map(|g| g["members"].as_array().unwrap().clone())
            .find(|m| m["kind"] == "object")
            .unwrap();
        let outer = outer_index(groups);
        groups[outer]["members"].as_array_mut().unwrap().push(obj);
    })
}

fn loaded(bytes: &[u8]) -> Scene {
    let mut scene = Scene::new();
    scene.load_core(bytes).expect("the fixture loads");
    scene
}

fn notes(scene: &Scene) -> Value {
    serde_json::from_str(&scene.load_notes_json()).expect("load_notes_json is JSON")
}

fn count(v: &Value, key: &str) -> u64 {
    v[key]
        .as_u64()
        .unwrap_or_else(|| panic!("{key} is a number in {v}"))
}

fn assert_exactly_the_two_keys(v: &Value) {
    let mut keys: Vec<&str> = v
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["groups_untangled", "items_in_two_groups"], "{v}");
}

#[test]
fn a_clean_file_reports_zeros_and_nothing_else() {
    let scene = loaded(&chain_bytes());
    let v = notes(&scene);
    assert_exactly_the_two_keys(&v);
    assert_eq!(
        v,
        json!({ "groups_untangled": 0, "items_in_two_groups": 0 })
    );
}

#[test]
fn a_new_document_reports_zeros() {
    let scene = Scene::new();
    assert_eq!(
        notes(&scene),
        json!({ "groups_untangled": 0, "items_in_two_groups": 0 })
    );
}

#[test]
fn a_file_with_a_cycle_reports_the_groups_untangled() {
    let scene = loaded(&cycle_bytes());
    let v = notes(&scene);
    assert_exactly_the_two_keys(&v);
    assert!(count(&v, "groups_untangled") >= 1, "{v}");
    assert_eq!(count(&v, "items_in_two_groups"), 0, "{v}");
}

#[test]
fn a_file_with_a_double_membership_reports_the_items() {
    let scene = loaded(&double_bytes());
    let v = notes(&scene);
    assert_exactly_the_two_keys(&v);
    assert!(count(&v, "items_in_two_groups") >= 1, "{v}");
    assert_eq!(count(&v, "groups_untangled"), 0, "{v}");
}

#[test]
fn save_then_reopen_reports_zeros() {
    for bytes in [cycle_bytes(), double_bytes()] {
        let first = loaded(&bytes);
        let saved = first.save();
        let again = loaded(&saved);
        assert_eq!(
            notes(&again),
            json!({ "groups_untangled": 0, "items_in_two_groups": 0 })
        );
    }
}

#[test]
fn a_later_clean_load_replaces_the_notes_of_the_earlier_one() {
    // The handle is reused across Open and New: the notes belong to the
    // current file only.
    let mut scene = loaded(&cycle_bytes());
    assert!(count(&notes(&scene), "groups_untangled") >= 1);
    scene.load_core(&chain_bytes()).unwrap();
    assert_eq!(
        notes(&scene),
        json!({ "groups_untangled": 0, "items_in_two_groups": 0 })
    );
    scene.load_core(&Document::new().save()).unwrap();
    assert_eq!(
        notes(&scene),
        json!({ "groups_untangled": 0, "items_in_two_groups": 0 })
    );
}
