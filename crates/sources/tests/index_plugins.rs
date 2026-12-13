//! The `plugins` entry of `hew.json` (INDEX-PLAN I8 and I9): `signature`
//! and `key` are optional, absent or `null`; `icon` is an optional relative
//! path to a PNG. Written before the change to `parse_plugin`.
//!
//! The assertions read the entry through its serialized JSON, so they say
//! what the parser keeps without depending on whether a field is `String`
//! or `Option<String>`.
mod common;
use common::*;
use serde_json::{Value, json};

/// A well-shaped `plugins` entry with the given extra keys merged in.
fn plugin(extra: Value) -> Value {
    let mut e = json!({
        "id": "com.example.cutlist",
        "version": "1.2.0",
        "package": "plugins/cutlist.hewplugin",
        "sha256": SHA,
        "bytes": 1234,
        "hew": 1,
        "signature": "c2ln",
        "key": "a2V5",
    });
    for (k, v) in extra.as_object().unwrap() {
        e[k] = v.clone();
    }
    e
}

/// The same entry with `signature` and `key` absent.
fn without_sig_key(mut e: Value) -> Value {
    let o = e.as_object_mut().unwrap();
    o.remove("signature");
    o.remove("key");
    e
}

/// The parsed `plugins` of an index holding one `plugins` entry.
fn parsed(entry: Value) -> Vec<Value> {
    let v = with_top(|v| v["plugins"] = json!([entry]));
    let idx = parse(&v).unwrap_or_else(|e| panic!("the index should parse: {e:?}"));
    idx.plugins
        .iter()
        .map(|p| serde_json::to_value(p).unwrap())
        .collect()
}

// ---- signature and key (I8) ----------------------------------------------

#[test]
fn a_plugin_entry_without_signature_or_key_is_kept() {
    let got = parsed(without_sig_key(plugin(json!({}))));
    assert_eq!(got.len(), 1, "an entry with no signature or key is kept");
    assert!(
        got[0]["signature"].is_null(),
        "absent signature reads as no signature"
    );
    assert!(got[0]["key"].is_null(), "absent key reads as no key");
}

#[test]
fn a_plugin_entry_with_null_signature_or_key_is_kept() {
    let got = parsed(plugin(json!({ "signature": null, "key": null })));
    assert_eq!(
        got.len(),
        1,
        "null signature and key are the same as absent"
    );
    assert!(got[0]["signature"].is_null());
    assert!(got[0]["key"].is_null());
}

#[test]
fn a_plugin_entry_with_a_signature_and_key_keeps_them_as_given() {
    let got = parsed(plugin(json!({ "signature": "c2ln", "key": "a2V5" })));
    assert_eq!(got.len(), 1);
    assert_eq!(got[0]["signature"], json!("c2ln"));
    assert_eq!(got[0]["key"], json!("a2V5"));
}

#[test]
fn a_plugin_entry_with_a_signature_or_key_of_the_wrong_type_is_dropped() {
    // The wrong-shape rule of `plugins` (6.1): the entry is ignored, and
    // the index still parses.
    for extra in [
        json!({ "signature": 5 }),
        json!({ "signature": ["c2ln"] }),
        json!({ "key": true }),
        json!({ "key": { "k": "v" } }),
    ] {
        assert!(
            parsed(plugin(extra.clone())).is_empty(),
            "a wrong-typed field should drop the entry: {extra}"
        );
    }
}

// ---- icon (I9) -------------------------------------------------------------

#[test]
fn a_plugin_entry_without_an_icon_is_kept_with_none() {
    let got = parsed(plugin(json!({})));
    assert_eq!(got.len(), 1);
    assert!(got[0]["icon"].is_null(), "absent icon reads as no icon");
}

#[test]
fn a_null_icon_is_the_same_as_an_absent_one() {
    let got = parsed(plugin(json!({ "icon": null })));
    assert_eq!(got.len(), 1, "a null icon keeps the entry");
    assert!(got[0]["icon"].is_null());
}

#[test]
fn a_relative_png_icon_path_is_kept() {
    let got = parsed(plugin(json!({ "icon": "icons/cutlist.png" })));
    assert_eq!(got.len(), 1);
    assert_eq!(got[0]["icon"], json!("icons/cutlist.png"));
}

#[test]
fn an_icon_of_the_wrong_type_is_dropped() {
    for extra in [json!({ "icon": 5 }), json!({ "icon": { "path": "x.png" } })] {
        assert!(
            parsed(plugin(extra.clone())).is_empty(),
            "a non-string icon is the wrong shape: {extra}"
        );
    }
}

#[test]
fn a_hostile_icon_path_never_becomes_the_icon() {
    // I9 does not say whether a bad icon drops the entry or only the icon
    // (see the result file). Either outcome passes: the icon must not be
    // kept.
    for path in [
        "/abs/icon.png",
        "../icon.png",
        "icons\\icon.png",
        "icons/icon.jpg",
    ] {
        let got = parsed(plugin(json!({ "icon": path })));
        if let Some(entry) = got.first() {
            assert!(
                entry["icon"].is_null(),
                "a hostile or non-PNG icon path was kept: {path:?}"
            );
        }
    }
}
