//! Data from a newer Hew at the wasm boundary (future-proof-files W7):
//! `newer_data_json`, `discard_leftovers`, a node's `newer` state and
//! freeze reason, and the codes of the refusals. The files are the W0 kit's
//! (`crates/kernel/tests/common`), shared by path.

#[path = "../../kernel/tests/common/format_scan.rs"]
mod format_scan;
#[path = "../../kernel/tests/common/future_file.rs"]
mod future_file;

use super::*;
use serde_json::{Value, json};

fn loaded(bytes: &[u8]) -> Scene {
    let mut scene = Scene::new();
    scene.load_core(bytes).expect("the fixture loads");
    scene
}

fn newer_data(scene: &Scene) -> Value {
    serde_json::from_str(&scene.newer_data_json()).unwrap()
}

fn object_of(scene: &Scene, sid: u64) -> u64 {
    scene
        .doc
        .sids()
        .find_map(|(e, s)| match e {
            kernel::EntityRef::Object(o) if s == sid => Some(o.data().as_ffi()),
            _ => None,
        })
        .expect("a live object has that sid")
}

fn group_of(scene: &Scene, sid: u64) -> u64 {
    scene
        .doc
        .sids()
        .find_map(|(e, s)| match e {
            kernel::EntityRef::Group(g) if s == sid => Some(g.data().as_ffi()),
            _ => None,
        })
        .expect("a live group has that sid")
}

fn instance_of(scene: &Scene, sid: u64) -> u64 {
    scene
        .doc
        .sids()
        .find_map(|(e, s)| match e {
            kernel::EntityRef::Instance(i) if s == sid => Some(i.data().as_ffi()),
            _ => None,
        })
        .expect("a live instance has that sid")
}

fn code(e: &ApiError) -> &str {
    e.0.split_once(':').map_or(e.0.as_str(), |(c, _)| c)
}

#[test]
fn a_plain_document_reports_nothing_newer() {
    let scene = Scene::new();
    assert_eq!(
        newer_data(&scene),
        json!({ "features": [], "leftovers": [], "touched": 0, "readonlyOwners": 0 })
    );
}

#[test]
fn newer_data_json_lists_each_carried_feature() {
    let f = future_file::keep();
    let scene = loaded(&f.bytes);
    let report = newer_data(&scene);
    let mut names: Vec<(String, String, u64)> = report["features"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| {
            assert_eq!(x["since"], "9.9.0");
            assert_eq!(x["rule"], "keep");
            assert_eq!(x["approx"], false);
            (
                x["name"].as_str().unwrap().to_string(),
                x["rule"].as_str().unwrap().to_string(),
                x["owners"].as_u64().unwrap(),
            )
        })
        .collect();
    names.sort();
    assert_eq!(
        names.iter().map(|n| n.0.as_str()).collect::<Vec<_>>(),
        ["future-keep-doc", "future-keep-guide", "future-keep-key"]
    );
    assert_eq!(report["leftovers"], json!([]));
    assert_eq!(report["touched"], 0);
    // Nothing is marked changed by opening it.
    assert!(scene.at_saved_mark());
}

#[test]
fn a_container_that_needs_a_later_hew_names_the_release() {
    let f = future_file::container_35();
    let mut scene = Scene::new();
    let e = scene.load_core(&f.bytes).unwrap_err();
    assert_eq!(code(&e), "UnsupportedVersion", "{}", e.0);
    assert!(e.0.ends_with("(needs Hew 9.9.0)"), "{}", e.0);
    // A newer geometry layout names no release.
    let f = future_file::geometry_13();
    let e = scene.load_core(&f.bytes).unwrap_err();
    assert_eq!(code(&e), "UnsupportedVersion", "{}", e.0);
    assert!(!e.0.contains("(needs Hew"), "{}", e.0);
}

#[test]
fn a_read_only_node_reports_newer_and_refuses_edits_with_newer_node() {
    let f = future_file::readonly();
    let mut scene = loaded(&f.bytes);
    let loose = object_of(&scene, f.sid("loose"));
    let plain = object_of(&scene, f.sid("plain"));

    let newer: Value =
        serde_json::from_str(&scene.node_newer_json(0, loose).unwrap().unwrap()).unwrap();
    assert_eq!(
        newer,
        json!({ "since": "9.9.0", "readonly": true, "approx": false })
    );
    assert!(scene.node_newer_json(0, plain).unwrap().is_none());

    // Frozen, by "newer", and not locked.
    assert!(scene.node_frozen(0, loose).unwrap().is_some());
    assert!(!scene.node_locked(0, loose).unwrap());
    assert_eq!(
        scene.node_frozen_reason(0, loose).unwrap().as_deref(),
        Some("newer")
    );
    assert_eq!(scene.node_frozen_reason(0, plain).unwrap(), None);

    let e = scene
        .set_node_name(0, loose, Some("renamed".into()))
        .unwrap_err();
    assert_eq!(code(&e), "NewerNode", "{}", e.0);
    assert!(e.0.contains("9.9.0"), "{}", e.0);
    scene
        .set_node_name(0, plain, Some("renamed".into()))
        .unwrap();

    // A user lock on top answers "newer" still, and Unlock does not clear it.
    scene.set_nodes_locked(&[0], &[loose], true).unwrap();
    assert_eq!(
        scene.node_frozen_reason(0, loose).unwrap().as_deref(),
        Some("newer")
    );
    scene.set_nodes_locked(&[0], &[loose], false).unwrap();
    assert!(scene.node_frozen(0, loose).unwrap().is_some());
}

#[test]
fn a_member_of_a_read_only_group_is_refused_through_the_group() {
    let f = future_file::readonly();
    let scene = loaded(&f.bytes);
    let plain_member = object_of(&scene, f.sid("group_plain"));
    let group = group_of(&scene, f.sid("group"));
    // The group row is plain; its read-only member freezes the move of the
    // group, not the plain member's own row.
    assert!(scene.node_newer_json(0, plain_member).unwrap().is_none());
    assert!(scene.node_newer_json(1, group).unwrap().is_none());
    assert_eq!(scene.node_frozen_reason(0, plain_member).unwrap(), None);
}

#[test]
fn a_read_only_definition_freezes_its_contents_not_its_placements() {
    let f = future_file::readonly_def();
    let scene = loaded(&f.bytes);
    let inst = instance_of(&scene, f.sid("instance_1"));
    // The placement is not frozen by its definition's newer data.
    assert_eq!(scene.node_frozen_reason(2, inst).unwrap(), None);
    assert!(scene.node_newer_json(2, inst).unwrap().is_none());
    let report = newer_data(&scene);
    assert_eq!(report["features"][0]["rule"], "readonly");
}

#[test]
fn approx_and_tied_state_is_reported_on_the_node() {
    let f = future_file::approx();
    let scene = loaded(&f.bytes);
    let ro = object_of(&scene, f.sid("readonly_box"));
    let tied = object_of(&scene, f.sid("tied_box"));
    let ro: Value = serde_json::from_str(&scene.node_newer_json(0, ro).unwrap().unwrap()).unwrap();
    assert_eq!(
        ro,
        json!({ "since": "9.9.0", "readonly": true, "approx": true })
    );
    // A node frozen by nothing, holding tied data: newer, not read-only.
    let tied_id = tied;
    let tied: Value =
        serde_json::from_str(&scene.node_newer_json(0, tied_id).unwrap().unwrap()).unwrap();
    assert_eq!(
        tied,
        json!({ "since": "9.9.0", "readonly": false, "approx": true })
    );
    assert_eq!(scene.node_frozen_reason(0, tied_id).unwrap(), None);
}

#[test]
fn touched_rises_when_a_tied_owner_is_edited() {
    let f = future_file::tied();
    let mut scene = loaded(&f.bytes);
    assert_eq!(newer_data(&scene)["touched"], 0);
    let box_1 = object_of(&scene, f.sid("box_1"));
    // A rename keeps the fingerprint; a move of the box does not.
    scene
        .set_node_name(0, box_1, Some("renamed".into()))
        .unwrap();
    assert_eq!(newer_data(&scene)["touched"], 0);
    let to = [1.0, 0.0, 0.0, 0.5, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    scene.transform_selection(&[0], &[box_1], &[], &to).unwrap();
    assert_eq!(newer_data(&scene)["touched"], 1);
    scene.doc.undo().unwrap();
    assert_eq!(newer_data(&scene)["touched"], 0);
}

#[test]
fn discard_leftovers_clears_the_dialogs_list_and_marks_the_document_changed() {
    let f = future_file::leftover();
    let mut scene = loaded(&f.bytes);
    let report = newer_data(&scene);
    assert_eq!(report["leftovers"].as_array().unwrap().len(), 1, "{report}");
    assert_eq!(report["leftovers"][0]["feature"], "format-probe-ref");
    assert_eq!(
        report["leftovers"][0]["ownerSid"],
        f.sid("box_a").to_string()
    );
    assert!(scene.at_saved_mark());
    assert_eq!(scene.discard_leftovers().unwrap(), 1);
    assert!(!scene.at_saved_mark());
    assert_eq!(newer_data(&scene)["leftovers"], json!([]));
    // Nothing more to discard, and nothing recorded for it.
    assert_eq!(scene.discard_leftovers().unwrap(), 0);
}

#[test]
fn discard_leftovers_is_refused_inside_a_history_bracket() {
    let f = future_file::leftover();
    let mut scene = loaded(&f.bytes);
    scene.history_bracket_open().unwrap();
    let err = scene.discard_leftovers().unwrap_err();
    assert!(err.0.starts_with("HistoryBracketOpen:"), "{}", err.0);
    assert_eq!(newer_data(&scene)["leftovers"].as_array().unwrap().len(), 1);
    scene.history_bracket_abort().unwrap();
    assert!(scene.at_saved_mark(), "nothing changed");
    // Outside the bracket it goes through.
    assert_eq!(scene.discard_leftovers().unwrap(), 1);
}

#[test]
fn library_status_rows_say_why_a_definition_is_frozen() {
    let f = future_file::readonly_def();
    let mut scene = loaded(&f.bytes);
    let inst = instance_of(&scene, f.sid("instance_1"));
    scene
        .stamp_library_source(&[2], &[inst], "leg-1", "h1", None)
        .expect("the placement stamps");
    let rows = scene
        .library_status_core(&std::collections::BTreeMap::new())
        .unwrap();
    let rows = rows["links"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["locked"], true);
    assert_eq!(rows[0]["lockedReason"], "newer");
    assert_eq!(rows[0]["lockedSince"], "9.9.0");
}

#[test]
fn a_member_of_a_read_only_definition_answers_newer() {
    let f = future_file::readonly_def();
    let scene = loaded(&f.bytes);
    let comp = scene
        .doc
        .sids()
        .find_map(|(e, s)| match e {
            kernel::EntityRef::Component(c) if s == f.sid("component") => Some(c),
            _ => None,
        })
        .expect("the component is live");
    let member = scene.doc.def_members(*comp).unwrap()[0];
    let id = member.data().as_ffi();
    assert_eq!(
        scene.node_frozen_reason(0, id).unwrap().as_deref(),
        Some("newer")
    );
    let inst = instance_of(&scene, f.sid("instance_1"));
    // The placement answers nothing; the pick's object is what tells.
    assert_eq!(scene.node_frozen_reason(2, inst).unwrap(), None);
}
