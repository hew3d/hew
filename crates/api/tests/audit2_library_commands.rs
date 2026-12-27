//! `hew.library.*` against an in-memory library host.

use api::{
    Connection, DispatchOutcome, Grant, Host, LibraryItemEntry, LibraryListing, LibraryReadResult,
    LibraryWriteResult, LibraryWriteTarget, NoHost, Refusal, Request, RequestId, Response,
};
use kernel::{AttrTarget, AttrValue, Document};
use serde_json::{Value, json};
use std::collections::BTreeMap;

static REGISTRY: std::sync::LazyLock<api::Registry> =
    std::sync::LazyLock::new(api::Registry::protocol_1);

/// Items by path. A file that does not load lists as the headless host lists
/// it: no id, category "model", and its error.
#[derive(Default)]
struct MemHost {
    items: BTreeMap<String, Vec<u8>>,
    /// List in the opposite order, as another directory order would.
    reversed: bool,
}

impl MemHost {
    fn entry(path: &str, bytes: &[u8]) -> LibraryItemEntry {
        let summary = kernel::read_item_summary(bytes).ok();
        let meta = summary
            .as_ref()
            .and_then(|s| s.doc_attrs.get("hew.library").cloned())
            .unwrap_or(Value::Null);
        let text = |k: &str| meta.get(k).and_then(Value::as_str).map(str::to_string);
        LibraryItemEntry {
            path: path.to_string(),
            id: text("id"),
            name: text("name").unwrap_or_else(|| path.to_string()),
            category: text("category").unwrap_or_else(|| "model".to_string()),
            keywords: Vec::new(),
            collection: text("collection"),
            saved_at: text("savedAt"),
            size: bytes.len() as u64,
            mtime_ms: 0,
            error: summary.is_none().then(|| "not a .hew file".to_string()),
            summary,
        }
    }
}

impl Host for MemHost {
    fn library_list(&self) -> Result<LibraryListing, Refusal> {
        let mut items: Vec<_> = self
            .items
            .iter()
            .map(|(p, b)| MemHost::entry(p, b))
            .collect();
        if self.reversed {
            items.reverse();
        }
        Ok(LibraryListing {
            folder: "/fake/library".to_string(),
            items,
        })
    }

    fn library_read(&self, path: &str) -> Result<LibraryReadResult, Refusal> {
        let bytes = self
            .items
            .get(path)
            .ok_or_else(|| Refusal::api("load_failed", "no such item"))?;
        Ok(LibraryReadResult {
            path: path.to_string(),
            bytes: bytes.clone(),
            content_hash: format!("hash-{}", bytes.len()),
        })
    }

    fn library_write(
        &mut self,
        target: LibraryWriteTarget,
        bytes: &[u8],
    ) -> Result<LibraryWriteResult, Refusal> {
        let path = match target {
            LibraryWriteTarget::New { category, id, .. } => {
                let dir = match category {
                    "component" => "Components",
                    "material" => "Materials",
                    "profile" => "Profiles",
                    _ => "Models",
                };
                format!("{dir}/item-{id}.hew")
            }
            LibraryWriteTarget::Existing { path } => path.to_string(),
        };
        self.items.insert(path.clone(), bytes.to_vec());
        Ok(LibraryWriteResult {
            content_hash: format!("hash-{}", bytes.len()),
            path,
        })
    }

    fn library_remove(&mut self, path: &str) -> Result<(), Refusal> {
        self.items.remove(path);
        Ok(())
    }
}

struct Session {
    conn: Connection,
    doc: Document,
    next: i64,
}

impl Session {
    fn new() -> Session {
        let mut s = Session {
            conn: Connection::new(Grant::core(), "test"),
            doc: Document::new(),
            next: 0,
        };
        let host = &mut NoHost;
        s.ok(host, "hew.meta.hello", json!({ "protocol": 1 }));
        s.ok(host, "hew.doc.attach", json!({}));
        s
    }

    fn call(&mut self, host: &mut dyn Host, method: &str, params: Value) -> Response {
        self.next += 1;
        let request = Request {
            document: None,
            jsonrpc: "2.0".to_string(),
            id: Some(RequestId::Number(self.next)),
            method: method.to_string(),
            params: Some(params),
        };
        match self.conn.dispatch(&REGISTRY, &mut self.doc, host, request) {
            DispatchOutcome::Reply(r) => r,
            other => panic!("{method}: {other:?}"),
        }
    }

    fn ok(&mut self, host: &mut dyn Host, method: &str, params: Value) -> Value {
        let r = self.call(host, method, params);
        assert!(r.error.is_none(), "{method} failed: {:?}", r.error);
        r.result.unwrap()
    }

    /// One 1 m box; returns its public id.
    fn build_box(&mut self) -> String {
        let result = self.ok(
            &mut NoHost,
            "hew.doc.transact",
            json!({ "commands": [
                { "method": "hew.sketch.draw_rect", "as": "profile", "params": {
                    "plane": { "ground": true },
                    "corner_a": [0.0, 0.0, 0.0], "corner_b": [1.0, 1.0, 0.0] } },
                { "method": "hew.solid.extrude", "as": "box", "params": {
                    "region": { "$ref": "profile#/region_id" }, "distance": 1.0 } }
            ] }),
        );
        result["results"][1]["object_id"]
            .as_str()
            .unwrap()
            .to_string()
    }
}

fn item_bytes(id: &str, name: &str, category: &str) -> Vec<u8> {
    let mut doc = Document::new();
    for (key, value) in [("id", id), ("name", name), ("category", category)] {
        doc.attr_set(
            AttrTarget::Document,
            "hew.library",
            key,
            AttrValue::Text(value.to_string()),
        )
        .unwrap();
    }
    doc.save()
}

// Finding A-13: with two files carrying one id, which file a command by id
// acts on must not depend on the order the folder happens to list them in.
#[test]
fn a_duplicated_item_id_does_not_pick_a_file_by_listing_order() {
    let removed = |reversed: bool| -> Vec<String> {
        let paths = [
            "Components/chair-3f2a1b copy.hew",
            "Components/chair-3f2a1b.hew",
        ];
        let mut host = MemHost {
            reversed,
            ..MemHost::default()
        };
        for path in paths {
            host.items.insert(
                path.to_string(),
                item_bytes("id-chair", "Chair", "component"),
            );
        }
        let mut s = Session::new();
        s.call(
            &mut host,
            "hew.library.remove",
            json!({ "item": "id-chair" }),
        );
        paths
            .iter()
            .filter(|p| !host.items.contains_key(**p))
            .map(|p| p.to_string())
            .collect()
    };
    assert_eq!(removed(false), removed(true));
}

// Finding A-17: saving over a file this build cannot read must not destroy
// its bytes (it may be truncated, or written by a newer Hew).
#[test]
fn replacing_an_unreadable_item_keeps_its_old_bytes() {
    let old = b"written by a newer Hew, unreadable here".to_vec();
    let mut host = MemHost::default();
    host.items
        .insert("Models/house.hew".to_string(), old.clone());
    let mut s = Session::new();
    s.build_box();
    s.call(
        &mut host,
        "hew.library.save",
        json!({ "name": "House", "replace": "Models/house.hew" }),
    );
    assert!(
        host.items.values().any(|bytes| *bytes == old),
        "the unreadable file's bytes are gone: {:?}",
        host.items.keys().collect::<Vec<_>>()
    );
}

// Finding A-24: renaming a material item renames the material it gives.
#[test]
fn a_renamed_material_item_inserts_a_material_with_the_new_name() {
    let mut host = MemHost::default();
    let mut s = Session::new();
    let made = s.ok(
        &mut host,
        "hew.material.create",
        json!({ "name": "Bamboo", "color": [200, 160, 90, 255] }),
    );
    let material = made["results"][0]["material"].as_str().unwrap().to_string();
    let saved = s.ok(
        &mut host,
        "hew.library.save",
        json!({ "material": material, "name": "Bamboo" }),
    );
    s.ok(
        &mut host,
        "hew.library.update_meta",
        json!({ "item": saved["id"], "name": "Walnut" }),
    );
    let mut fresh = Session::new();
    fresh.ok(
        &mut host,
        "hew.library.insert",
        json!({ "item": saved["id"] }),
    );
    let names: Vec<_> = fresh
        .doc
        .materials()
        .values()
        .map(|m| m.name.clone())
        .collect();
    assert_eq!(names, ["Walnut"]);
}

// Finding A-25: a component saved or renamed through the API carries the
// Library name when it is inserted, as one saved by the app does.
#[test]
fn an_inserted_component_carries_the_name_given_in_the_library() {
    let mut host = MemHost::default();
    let mut s = Session::new();
    let object = s.build_box();
    let saved = s.ok(
        &mut host,
        "hew.library.save",
        json!({ "selection": [object], "name": "Shelf" }),
    );

    let inserted_name = |host: &mut MemHost| -> Option<String> {
        let mut fresh = Session::new();
        fresh.ok(host, "hew.library.insert", json!({ "item": saved["id"] }));
        let doc = &fresh.doc;
        let ids = doc.component_ids();
        assert_eq!(ids.len(), 1);
        doc.component_name(ids[0]).map(str::to_string)
    };

    let after_save = inserted_name(&mut host);
    s.ok(
        &mut host,
        "hew.library.update_meta",
        json!({ "item": saved["id"], "name": "Bookcase" }),
    );
    let after_rename = inserted_name(&mut host);
    assert_eq!(
        (after_save.as_deref(), after_rename.as_deref()),
        (Some("Shelf"), Some("Bookcase"))
    );
}

// Finding C-02: an envelope that fails must not leave the Library changed,
// whether by a remove, a rename or a save.
#[test]
#[ignore = "finding C-02: held, see the audit findings"]
fn a_failed_transaction_leaves_the_library_as_it_was() {
    let mut s = Session::new();
    s.build_box();
    let mut changed = Vec::new();
    for (method, params) in [
        ("hew.library.remove", json!({ "item": "id-house" })),
        (
            "hew.library.update_meta",
            json!({ "item": "id-house", "name": "Renamed" }),
        ),
        ("hew.library.save", json!({ "name": "Another" })),
        (
            "hew.library.save",
            json!({ "name": "House", "replace": "id-house" }),
        ),
    ] {
        let mut host = MemHost::default();
        host.items.insert(
            "Models/house.hew".to_string(),
            item_bytes("id-house", "House", "model"),
        );
        let before = host.items.clone();
        let reply = s.call(
            &mut host,
            "hew.doc.transact",
            json!({ "commands": [
                { "method": method, "params": params },
                { "method": "hew.library.describe", "params": { "item": "no-such-item" } }
            ] }),
        );
        assert!(reply.error.is_some(), "the second command must fail");
        if host.items != before {
            changed.push(format!("{method} {params}"));
        }
    }
    assert!(
        changed.is_empty(),
        "the Library kept changes from failed transactions: {changed:#?}"
    );
}

// Finding C-10: an empty selection is not "the whole document", and must not
// write it over an existing item.
#[test]
fn saving_an_empty_selection_does_not_overwrite_an_item_with_the_document() {
    let old = item_bytes("id-house", "House", "model");
    let mut host = MemHost::default();
    host.items
        .insert("Models/house.hew".to_string(), old.clone());
    let mut s = Session::new();
    s.build_box();
    s.call(
        &mut host,
        "hew.library.save",
        json!({ "selection": [], "name": "House", "replace": "id-house" }),
    );
    assert!(
        host.items["Models/house.hew"] == old,
        "the item was overwritten by a save of nothing"
    );
}

/// Changes the item between the first read of it and the next, as a save
/// from the app does.
struct SavedMeanwhile {
    inner: MemHost,
    reads: std::cell::Cell<u32>,
    newer: Vec<u8>,
}

impl Host for SavedMeanwhile {
    fn library_list(&self) -> Result<LibraryListing, Refusal> {
        self.inner.library_list()
    }
    fn library_read(&self, path: &str) -> Result<LibraryReadResult, Refusal> {
        self.reads.set(self.reads.get() + 1);
        let mut read = self.inner.library_read(path)?;
        if self.reads.get() > 1 && read.bytes != self.newer {
            read.bytes = self.newer.clone();
            read.content_hash = "newer".to_string();
        } else if read.bytes == self.newer {
            read.content_hash = "newer".to_string();
        }
        Ok(read)
    }
    fn library_write(
        &mut self,
        target: LibraryWriteTarget,
        bytes: &[u8],
    ) -> Result<LibraryWriteResult, Refusal> {
        self.inner.library_write(target, bytes)
    }
}

// Finding A-10: a save that lands while update_meta runs is kept.
#[test]
fn update_meta_keeps_a_save_that_landed_while_it_ran() {
    let path = "Models/house.hew";
    let mut inner = MemHost::default();
    inner
        .items
        .insert(path.to_string(), item_bytes("id-house", "House", "model"));
    let mut host = SavedMeanwhile {
        inner,
        reads: Default::default(),
        newer: item_bytes("id-house", "House", "material"),
    };
    let mut s = Session::new();
    s.ok(
        &mut host,
        "hew.library.update_meta",
        json!({ "item": path, "name": "Home" }),
    );
    let entry = MemHost::entry(path, &host.inner.items[path]);
    assert_eq!(entry.name, "Home");
    assert_eq!(entry.category, "material", "the newer save was undone");
}

/// The Library name of the item at `path`.
fn item_name(host: &MemHost, path: &str) -> String {
    MemHost::entry(path, &host.items[path]).name
}

// A lock on the only thing in the document blocks neither saving the whole
// document to the Library nor renaming the item afterwards.
#[test]
fn a_locked_sole_object_group_or_component_can_be_saved_and_renamed() {
    for kind in ["object", "group", "component"] {
        let mut host = MemHost::default();
        let mut s = Session::new();
        s.build_box();
        let object = s.doc.top_level_nodes()[0];
        let node = match kind {
            "object" => object,
            "group" => kernel::NodeId::Group(s.doc.group_nodes(&[object]).unwrap().0),
            _ => kernel::NodeId::Instance(s.doc.make_component(&[object]).unwrap().1),
        };
        s.doc.set_nodes_locked(&[node], true).unwrap();

        let saved = s.ok(&mut host, "hew.library.save", json!({ "name": "Jig" }));
        let path = saved["path"].as_str().unwrap().to_string();
        assert_eq!(item_name(&host, &path), "Jig", "{kind}");
        s.ok(
            &mut host,
            "hew.library.update_meta",
            json!({ "item": saved["id"], "name": "Fixture" }),
        );
        assert_eq!(item_name(&host, &path), "Fixture", "{kind}");
        let item = Document::load(&host.items[&path]).unwrap();
        assert!(
            item.node_locked(item.top_level_nodes()[0]),
            "{kind}: the item lost its lock"
        );
    }
}

// On a host with its own Library, `replace_entry` never picks the file that
// is written: alone it makes a new item, and with `replace` the Library's
// own listing of that item is what counts.
#[test]
fn replace_entry_never_picks_the_file_on_a_host_with_a_library() {
    let house = item_bytes("id-house", "House", "model");
    let ogee = item_bytes("id-ogee", "Ogee", "profile");
    let mut host = MemHost::default();
    for (path, bytes) in [("Models/house.hew", &house), ("Profiles/ogee.hew", &ogee)] {
        host.items.insert(path.to_string(), bytes.clone());
    }
    let mut s = Session::new();
    s.build_box();
    let entry = |path: &str| json!({ "path": path, "category": "model", "id": "id-house" });

    for path in ["Models/house.hew", "Profiles/ogee.hew"] {
        let saved = s.ok(
            &mut host,
            "hew.library.save",
            json!({ "name": "Mine", "replace_entry": entry(path) }),
        );
        assert_ne!(saved["path"], path);
        assert_ne!(saved["id"], "id-house", "a new item has its own id");
    }
    assert!(host.items["Models/house.hew"] == house, "house overwritten");
    assert!(host.items["Profiles/ogee.hew"] == ogee, "ogee overwritten");

    // The profile's real category is read, not the one the caller gives.
    let reply = s.call(
        &mut host,
        "hew.library.save",
        json!({ "name": "Mine", "replace": "id-ogee", "replace_entry": entry("Profiles/ogee.hew") }),
    );
    assert!(reply.error.is_some(), "{reply:?}");
    assert!(host.items["Profiles/ogee.hew"] == ogee, "ogee overwritten");

    // `replace` names the file; the entry's other path is not touched.
    let saved = s.ok(
        &mut host,
        "hew.library.save",
        json!({ "name": "Mine", "replace": "id-house", "replace_entry": entry("Profiles/ogee.hew") }),
    );
    assert_eq!(saved["path"], "Models/house.hew");
    assert!(host.items["Profiles/ogee.hew"] == ogee, "ogee overwritten");
}
