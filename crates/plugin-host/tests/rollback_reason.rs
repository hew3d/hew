//! Why Roll back would fail, answered before it is pressed
//! (`store::rollback_block`), one reason per test. A block by the plugin
//! list is the host's to add: the store holds no list.

#![cfg(all(hew_preview, feature = "fs"))]

mod common;

use common::*;
use plugin_host::store::{self, Listed, PluginDir};
use plugin_host::{InstallSource, Package, read_package_zip};
use serde_json::{Value, json};
use std::path::PathBuf;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("hew-plugin-back-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn store(&self) -> PluginDir {
        PluginDir::at(self.0.join("plugins"))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const ID: &str = "com.example.fixture";
const DEP: &str = "com.example.dep";

fn version(v: &str) -> semver::Version {
    semver::Version::parse(v).unwrap()
}

fn package(id: &str, v: &str, extra: Value) -> Package {
    let mut m = json!({
        "manifest": 1, "id": id, "name": "Fixture", "version": v, "api": 1,
        "main": "dist/background.js", "permissions": ["model.read"]
    });
    for (k, value) in extra.as_object().unwrap() {
        m[k] = value.clone();
    }
    let entries: Vec<(String, Vec<u8>)> = vec![
        ("hew-plugin.json".into(), m.to_string().into_bytes()),
        ("dist/background.js".into(), b"// nothing".to_vec()),
    ];
    read_package_zip(&stored_zip(&entries)).expect("the fixture parses")
}

/// Installs under a Hew new enough for any fixture.
fn install(dir: &PluginDir, package: Package) {
    let pending = store::stage(
        dir,
        package,
        InstallSource::File {
            name: "fixture.hewplugin".into(),
        },
        store::Origin::default(),
        &version("99.0.0"),
        1_000,
    )
    .expect("stages");
    store::commit(dir, pending, true, 2_000)
        .expect("commits")
        .expect("accepted");
}

fn reason(dir: &PluginDir) -> Value {
    serde_json::to_value(store::rollback_block(dir, ID, &version("1.4.0"))).unwrap()
}

fn commands(id: &str) -> Value {
    json!({ "contributes": { "commands": [{
        "id": id, "class": "read_only", "summary": "Runs.",
        "params": { "type": "object", "additionalProperties": false },
        "result": { "type": "object", "additionalProperties": false }
    }] } })
}

#[test]
fn an_earlier_version_that_can_come_back_has_no_reason() {
    let scratch = Scratch::new("fine");
    let dir = scratch.store();
    install(&dir, package(ID, "1.0.0", json!({})));
    install(&dir, package(ID, "2.0.0", json!({})));
    assert_eq!(reason(&dir), Value::Null);
}

#[test]
fn needs_a_newer_hew() {
    let scratch = Scratch::new("hew");
    let dir = scratch.store();
    install(&dir, package(ID, "1.0.0", json!({ "hew": ">=99" })));
    install(&dir, package(ID, "2.0.0", json!({})));
    assert_eq!(reason(&dir), json!({ "reason": "needs_hew" }));
}

#[test]
fn needs_plugins_that_are_gone_naming_each() {
    let scratch = Scratch::new("plugin");
    let dir = scratch.store();
    let other = "com.example.other";
    install(&dir, package(DEP, "1.0.0", json!({})));
    install(&dir, package(other, "1.0.0", json!({})));
    let requires = json!({ "requires": [
        { "id": DEP, "range": "^1" }, { "id": other, "range": "^1" }
    ] });
    install(&dir, package(ID, "1.0.0", requires.clone()));
    install(&dir, package(ID, "2.0.0", json!({})));
    assert_eq!(reason(&dir), Value::Null);
    store::uninstall(&dir, DEP).unwrap();
    store::uninstall(&dir, other).unwrap();
    assert_eq!(
        reason(&dir),
        json!({ "reason": "needs_plugin", "names": [DEP, other] })
    );
    // The cause goes away.
    install(&dir, package(DEP, "1.0.0", json!({})));
    install(&dir, package(other, "1.0.0", json!({})));
    assert_eq!(reason(&dir), Value::Null);
}

#[test]
fn a_command_name_another_plugin_took_naming_it() {
    let scratch = Scratch::new("command");
    let dir = scratch.store();
    install(&dir, package(ID, "1.0.0", commands("tool.run")));
    install(&dir, package(ID, "2.0.0", json!({})));
    install(
        &dir,
        package("com.example.fixture.tool", "1.0.0", commands("run")),
    );
    assert_eq!(
        reason(&dir),
        json!({ "reason": "command_name_taken", "name": "com.example.fixture.tool.run" })
    );
}

/// The earlier version requires a plugin that has come to require this one.
/// Installing nothing would clear it, so it is not `needs_plugin`.
#[test]
fn an_earlier_version_and_another_plugin_that_need_each_other() {
    let scratch = Scratch::new("cycle");
    let dir = scratch.store();
    let requires = |id: &str| json!({ "requires": [{ "id": id, "range": "*" }] });
    install(&dir, package(DEP, "1.0.0", json!({})));
    install(&dir, package(ID, "1.0.0", requires(DEP)));
    install(&dir, package(ID, "2.0.0", json!({})));
    install(&dir, package(DEP, "2.0.0", requires(ID)));
    assert_eq!(reason(&dir), json!({ "reason": "dependency_cycle" }));
}

/// No earlier version, or one that cannot be read: the row offers no roll
/// back, so there is no reason either.
#[test]
fn no_earlier_version_and_an_unreadable_one_have_no_row_to_explain() {
    let scratch = Scratch::new("none");
    let dir = scratch.store();
    install(&dir, package(ID, "1.0.0", json!({})));
    assert_eq!(reason(&dir), Value::Null);
    install(&dir, package(ID, "2.0.0", json!({})));
    std::fs::write(
        dir.root().join(ID).join("previous").join("installed.json"),
        br#"{"schema": 99}"#,
    )
    .unwrap();
    assert_eq!(reason(&dir), Value::Null);
    let rows = store::list(&dir);
    assert!(
        matches!(
            rows.as_slice(),
            [Listed::Installed {
                previous_version: None,
                ..
            }]
        ),
        "{rows:?}"
    );
}
