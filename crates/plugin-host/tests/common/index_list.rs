//! Plugin lists and installed states built in code, for the offer and view
//! tests. Lists go through `parse_list`, so they are lists Hew can read.

#![allow(dead_code)]

use plugin_host::index::{InstalledState, PluginList, SourceKind, parse_list};
use plugin_host::semver::Version;
use serde_json::{Value, json};

pub const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
pub const COMMIT: &str = "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2";

pub const A: &str = "com.example.alpha";
pub const B: &str = "com.example.beta";

pub fn v(s: &str) -> Version {
    Version::parse(s).unwrap()
}

/// The Hew the tests run as.
pub fn running() -> Version {
    v("1.6.0")
}

/// A version entry that is `ok` and that every Hew can run.
pub fn ver(version: &str) -> Value {
    json!({
        "version": version, "commit": COMMIT, "package": format!("p-{version}.hewplugin"),
        "sha256": SHA, "bytes": 10, "api": 1,
        "permissions": ["model.read"], "optionalPermissions": [],
        "startup": false, "windows": false, "requires": [],
        "authority": {
            "permissions": ["model.read"], "optionalPermissions": [], "startup": false,
            "windows": false, "name": "Alpha", "activationReason": null,
            "commands": [], "contributes": []
        },
        "status": "ok", "seen": "2026-12-01T00:00:00Z"
    })
}

/// [`ver`] with `key` set to `value`.
pub fn with(mut entry: Value, key: &str, value: Value) -> Value {
    entry[key] = value;
    entry
}

pub fn status(version: &str, status: &str) -> Value {
    with(ver(version), "status", json!(status))
}

pub fn hew(version: &str, range: &str) -> Value {
    with(ver(version), "hewRange", json!(range))
}

pub fn api(version: &str, api: u64) -> Value {
    with(ver(version), "api", json!(api))
}

pub fn requires(version: &str, id: &str, range: &str) -> Value {
    with(
        ver(version),
        "requires",
        json!([{ "id": id, "range": range }]),
    )
}

/// A listed plugin; `highest` is the first version's.
pub fn plugin(id: &str, versions: Vec<Value>) -> Value {
    let highest = versions
        .first()
        .map_or(json!("0.0.0"), |x| x["version"].clone());
    json!({
        "id": id, "source": "github:example/x", "listed": true,
        "name": format!("Name of {id}"), "description": "Does a thing.",
        "author": { "name": "Example Author" }, "license": "MIT",
        "shop": false, "highest": highest, "versions": versions
    })
}

pub fn delisted(id: &str, versions: Vec<Value>) -> Value {
    with(plugin(id, versions), "listed", json!(false))
}

pub fn block_id(id: &str) -> Value {
    json!({ "id": id, "reason": "Bad.", "link": "https://example.com/why" })
}

pub fn block_version(id: &str, version: &str) -> Value {
    json!({ "id": id, "version": version, "reason": "Broken." })
}

pub fn list(plugins: Vec<Value>, blocked: Vec<Value>) -> PluginList {
    let n = plugins.len();
    let versions: usize = plugins
        .iter()
        .map(|p| p["versions"].as_array().unwrap().len())
        .sum();
    let text = json!({
        "hew": 1, "built": "2026-12-10T00:00:00Z", "plugins": plugins, "blocked": blocked
    })
    .to_string();
    let list = parse_list(text.as_bytes()).expect("a readable list");
    assert_eq!(
        list.plugins.len(),
        n,
        "a plugin was dropped from the fixture"
    );
    assert_eq!(
        list.plugins.iter().map(|p| p.versions.len()).sum::<usize>(),
        versions,
        "a version was dropped from the fixture"
    );
    list
}

pub fn inst(id: &str, version: &str) -> InstalledState {
    InstalledState {
        id: id.into(),
        version: Some(v(version)),
        source: SourceKind::Index,
        ..InstalledState::default()
    }
}

pub fn unreadable(id: &str) -> InstalledState {
    InstalledState {
        id: id.into(),
        unreadable: true,
        ..InstalledState::default()
    }
}
