//! `hew.library.*` against a real Library folder: which of two files with
//! one id a command takes, and what happens to a file it cannot read.
#![cfg(unix)]

mod audit2_cli_support;

use audit2_cli_support::*;
use serde_json::json;

fn item_bytes() -> Vec<u8> {
    let mut doc = kernel::Document::new();
    for (key, value) in [("id", "aaaa1111"), ("name", "Keep"), ("category", "model")] {
        doc.attr_set(
            kernel::AttrTarget::Document,
            "hew.library",
            key,
            kernel::AttrValue::Text(value.to_string()),
        )
        .unwrap();
    }
    doc.save()
}

fn box_file(sb: &Sandbox) -> std::path::PathBuf {
    let path = sb.root.join("work.hew");
    std::fs::write(&path, kernel::Document::new().save()).unwrap();
    path
}

#[test]
fn a_command_by_id_takes_the_file_named_as_the_library_names_it() {
    let sb = Sandbox::new("twins");
    let models = sb.library.join("Models");
    std::fs::create_dir_all(&models).unwrap();
    let own = models.join("keep-aaaa11.hew");
    // Sorts before the file a save would make.
    let copy = models.join("keep-aaaa11 copy.hew");
    std::fs::write(&own, item_bytes()).unwrap();
    std::fs::write(&copy, item_bytes()).unwrap();

    let out = sb.dispatch_file(
        &box_file(&sb),
        "hew.library.remove",
        json!({ "item": "aaaa1111" }),
    );
    assert!(out.status.success(), "{}", describe(&out));
    assert!(!own.exists() && copy.exists(), "{}", describe(&out));
}

#[test]
fn replacing_an_unreadable_item_keeps_its_old_bytes_in_a_file_beside_it() {
    let sb = Sandbox::new("keep-old");
    let models = sb.library.join("Models");
    std::fs::create_dir_all(&models).unwrap();
    let item = models.join("house.hew");
    std::fs::write(&item, b"written by a newer Hew").unwrap();

    let out = sb.dispatch_file(
        &box_file(&sb),
        "hew.library.save",
        json!({ "name": "House", "replace": "Models/house.hew" }),
    );
    assert!(out.status.success(), "{}", describe(&out));
    assert_eq!(
        std::fs::read(models.join("house.hew.bak")).unwrap(),
        b"written by a newer Hew"
    );
    assert!(kernel::Document::load(&std::fs::read(&item).unwrap()).is_ok());

    let listed = sb.dispatch_file(&box_file(&sb), "hew.library.list", json!({}));
    assert!(!stdout(&listed).contains(".bak"), "{}", describe(&listed));
}
