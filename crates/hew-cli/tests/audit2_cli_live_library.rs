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
#[ignore = "finding B-08: held, see the audit findings"]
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
#[ignore = "finding A-16: held, see the audit findings"]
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
