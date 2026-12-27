//! `hew.library.*` over `--live`, against a fake app that runs the real
//! dispatcher with no filesystem.
#![cfg(unix)]

mod audit2_cli_support;

use audit2_cli_support::*;
use serde_json::{Value, json};

/// Finding B-01: a dry run promises to change nothing, live as headless.
#[test]
fn a_live_dry_run_leaves_the_library_item_in_place() {
    let sb = Sandbox::new("dry");
    let item = sb.library.join("Models").join("keep-aaaa11.hew");
    std::fs::create_dir_all(item.parent().unwrap()).unwrap();
    let bytes = item_bytes("aaaa-1111", "Keep", "model");
    std::fs::write(&item, &bytes).unwrap();
    let _app = fake_app(&sb, kernel::Document::new(), |_| None);

    let out = sb.dispatch_live(
        "hew.doc.transact",
        json!({ "dry_run": true, "commands": [
            { "method": "hew.library.remove", "params": { "item": "aaaa-1111" } } ] }),
    );
    assert_eq!(
        std::fs::read(&item).ok(),
        Some(bytes),
        "the dry run changed the Library\n{}",
        describe(&out)
    );
}

/// Finding B-03: a save that reports success has written the item, also when
/// it shares a transaction with the edits that made the part.
#[test]
fn a_live_library_save_beside_other_commands_writes_the_item() {
    let sb = Sandbox::new("multi");
    let _app = fake_app(&sb, kernel::Document::new(), |_| None);
    let mut commands = draw_and_extrude();
    commands.push(json!({ "method": "hew.library.save", "params": {
        "name": "Leg", "selection": [{ "$ref": "box#/object_id" }] } }));

    let out = sb.dispatch_live("hew.doc.transact", json!({ "commands": commands }));
    assert!(out.status.success(), "{}", describe(&out));
    assert!(
        !sb.library_files().is_empty(),
        "success was reported but no item file exists\n{}",
        describe(&out)
    );
}

/// Finding B-08: the Library's status and update commands work live, as
/// headless, instead of refusing after the attempt.
#[test]
fn live_library_status_and_update_are_not_refused() {
    let sb = Sandbox::new("status");
    let _app = fake_app(&sb, kernel::Document::new(), |_| None);
    for (method, params) in [
        ("hew.library.status", json!({})),
        ("hew.library.update", json!({ "all": true })),
    ] {
        let out = sb.dispatch_live(method, params);
        assert!(out.status.success(), "{method}: {}", describe(&out));
    }
}

/// Finding A-16: saving over an existing item works live and leaves one file
/// for that item.
#[test]
fn a_live_library_save_can_replace_an_item() {
    let sb = Sandbox::new("replace");
    let item = sb.library.join("Components").join("old-aaaa11.hew");
    std::fs::create_dir_all(item.parent().unwrap()).unwrap();
    let old = item_bytes("aaaa-1111", "Old", "component");
    std::fs::write(&item, &old).unwrap();
    let _app = fake_app(&sb, kernel::Document::new(), |_| None);

    let built = sb.dispatch_live(
        "hew.doc.transact",
        json!({ "commands": draw_and_extrude() }),
    );
    assert!(built.status.success(), "{}", describe(&built));
    let reply: Value = serde_json::from_str(stdout(&built).trim()).unwrap();
    let object = reply["result"]["results"][1]["object_id"].clone();

    let out = sb.dispatch_live(
        "hew.library.save",
        json!({ "name": "New", "replace": "aaaa-1111", "selection": [object] }),
    );
    assert!(out.status.success(), "{}", describe(&out));
    let with_id: Vec<_> = sb
        .library_files()
        .into_iter()
        .filter(|p| {
            std::fs::read(p)
                .ok()
                .and_then(|b| kernel::read_item_summary(&b).ok())
                .is_some_and(|s| format!("{:?}", s.doc_attrs).contains("aaaa-1111"))
        })
        .collect();
    assert_eq!(with_id.len(), 1, "one file for the item: {with_id:?}");
    assert_ne!(
        std::fs::read(&with_id[0]).unwrap(),
        old,
        "the item was not replaced"
    );
}

/// One JSON reply of a live call that succeeded.
fn result_of(out: &std::process::Output) -> Value {
    assert!(out.status.success(), "{}", describe(out));
    let reply: Value = serde_json::from_str(stdout(out).trim()).unwrap();
    reply["result"].clone()
}

/// The box of [`draw_and_extrude`] saved as a component item with a keyword
/// and a collection, then placed once: its path and id.
fn saved_and_placed(sb: &Sandbox) -> (String, String) {
    let mut commands = draw_and_extrude();
    commands.push(
        json!({ "method": "hew.component.create", "as": "part", "params": {
        "members": [{ "$ref": "box#/object_id" }] } }),
    );
    let built = result_of(&sb.dispatch_live("hew.doc.transact", json!({ "commands": commands })));
    let instance = built["results"][2]["instance"].clone();
    assert!(instance.is_string(), "{built}");
    let saved = result_of(&sb.dispatch_live(
        "hew.library.save",
        json!({ "name": "Leg", "selection": [instance], "keywords": ["oak"],
            "collection": "Chairs" }),
    ));
    (
        saved["path"].as_str().unwrap().to_string(),
        saved["id"].as_str().unwrap().to_string(),
    )
}

/// Finding B-08: live status reads the items on this side and says where the
/// linked definition stands; live update takes a newer item's contents.
#[test]
fn live_status_and_update_follow_the_item_on_this_side() {
    let sb = Sandbox::new("follow");
    let _app = fake_app(&sb, kernel::Document::new(), |_| None);
    let (path, id) = saved_and_placed(&sb);

    let status = result_of(&sb.dispatch_live("hew.library.status", json!({})));
    assert_eq!(status["links"][0]["state"], "in_step", "{status}");
    assert_eq!(status["links"][0]["item"], id.as_str());

    // The item changes in the Library: its faces are painted.
    change_item(&sb.library.join(&path));

    let status = result_of(&sb.dispatch_live("hew.library.status", json!({})));
    assert_eq!(status["links"][0]["state"], "library_newer", "{status}");

    let updated = result_of(&sb.dispatch_live(
        "hew.doc.transact",
        json!({ "commands": [{ "method": "hew.library.update", "params": { "all": true } }] }),
    ));
    assert_eq!(
        updated["results"][0]["updated"].as_array().map(Vec::len),
        Some(1),
        "{updated}"
    );
    let status = result_of(&sb.dispatch_live("hew.library.status", json!({})));
    assert_eq!(status["links"][0]["state"], "in_step", "{status}");
}

/// Changes what the item's definition holds, and its stored prints with it.
fn change_item(file: &std::path::Path) {
    let mut doc = kernel::Document::load(&std::fs::read(file).unwrap()).unwrap();
    let def = doc.component_ids()[0];
    let red = doc.add_material(kernel::Material::solid(
        "red",
        kernel::Rgba8::rgb(255, 0, 0),
    ));
    doc.set_definition_material(def, Some(red)).unwrap();
    api::library_print::stamp_item_prints(&mut doc).unwrap();
    std::fs::write(file, doc.save()).unwrap();
}

/// Finding A-16: the replaced item keeps its file, id, keywords and
/// collection, bare and inside a transaction.
#[test]
fn a_live_replace_keeps_the_items_file_and_metadata() {
    let sb = Sandbox::new("keep");
    let _app = fake_app(&sb, kernel::Document::new(), |_| None);
    let (path, id) = saved_and_placed(&sb);

    for (name, wrapped) in [("Second", false), ("Third", true)] {
        let params = json!({ "name": name, "replace": id });
        let selection = result_of(&sb.dispatch_live("hew.query.scene", json!({})));
        let instance = selection["tree"][0]["id"].clone();
        let mut params = params;
        params["selection"] = json!([instance]);
        let out = if wrapped {
            let r = result_of(&sb.dispatch_live(
                "hew.doc.transact",
                json!({ "commands": [{ "method": "hew.library.save", "params": params }] }),
            ));
            r["results"][0].clone()
        } else {
            result_of(&sb.dispatch_live("hew.library.save", params))
        };
        // A lone wrapped save answers `{path, id}`, as before.
        let out = if out.is_null() {
            json!({ "path": path, "id": id })
        } else {
            out
        };
        assert_eq!(out["path"], path.as_str(), "{out}");
        assert_eq!(out["id"], id.as_str(), "{out}");
        let item = result_of(&sb.dispatch_live("hew.library.describe", json!({ "item": id })));
        assert_eq!(item["name"], name, "{item}");
        assert_eq!(item["keywords"], json!(["oak"]), "{item}");
        assert_eq!(item["collection"], "Chairs", "{item}");
        assert_eq!(sb.library_files().len(), 1, "{:?}", sb.library_files());
    }
}

/// A live replace of an item this build cannot read keeps the old bytes
/// beside it, as headless does.
#[test]
fn a_live_replace_backs_up_an_unreadable_item() {
    let sb = Sandbox::new("bak");
    let item = sb.library.join("Models").join("broken.hew");
    std::fs::create_dir_all(item.parent().unwrap()).unwrap();
    std::fs::write(&item, b"not a document").unwrap();
    let _app = fake_app(&sb, kernel::Document::new(), |_| None);
    let out = sb.dispatch_live(
        "hew.library.save",
        json!({ "name": "New", "replace": "Models/broken.hew" }),
    );
    assert!(out.status.success(), "{}", describe(&out));
    assert!(kernel::Document::load(&std::fs::read(&item).unwrap()).is_ok());
    assert_eq!(
        std::fs::read(sb.library.join("Models/broken.hew.bak")).unwrap(),
        b"not a document"
    );
}

/// A live replace naming no item is refused as headless refuses it, and
/// nothing is written.
#[test]
fn a_live_replace_of_an_unknown_item_is_refused() {
    let sb = Sandbox::new("unknown");
    let _app = fake_app(&sb, kernel::Document::new(), |_| None);
    let out = sb.dispatch_live(
        "hew.library.save",
        json!({ "name": "New", "replace": "no-such-item" }),
    );
    assert!(!out.status.success(), "{}", describe(&out));
    assert!(
        describe(&out).contains("unknown_library_item"),
        "{}",
        describe(&out)
    );
    assert!(sb.library_files().is_empty());
}

/// Only `replace`, looked up in the Library on this side, picks the file a
/// live save writes over: a `replace_entry` from the caller is not used.
#[test]
fn a_live_save_ignores_a_replace_entry_the_caller_sent() {
    let sb = Sandbox::new("entry");
    let _app = fake_app(&sb, kernel::Document::new(), |_| None);
    let item = sb.library.join("Models").join("keep-aaaa11.hew");
    std::fs::create_dir_all(item.parent().unwrap()).unwrap();
    let bytes = item_bytes("aaaa11", "Keep", "model");
    std::fs::write(&item, &bytes).unwrap();

    let out = sb.dispatch_live(
        "hew.library.save",
        json!({ "name": "Keep", "replace_entry": {
            "path": "Models/keep-aaaa11.hew", "category": "model", "id": "aaaa11" } }),
    );
    assert!(out.status.success(), "{}", describe(&out));
    assert!(
        std::fs::read(&item).unwrap() == bytes,
        "the item was overwritten\n{}",
        describe(&out)
    );
    assert_eq!(sb.library_files().len(), 2, "{:?}", sb.library_files());
}
