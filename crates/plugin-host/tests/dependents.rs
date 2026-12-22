//! Plugins that require other plugins: removing one that is required turns
//! its dependents off, and a plugin whose requirement is missing or off
//! cannot be turned on.

#![cfg(all(hew_preview, feature = "fs"))]

mod common;

use common::*;
use plugin_host::store::{self, PluginDir};
use plugin_host::{InstallSource, Package, read_package_zip};
use serde_json::json;
use std::path::PathBuf;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("hew-plugin-deps-{tag}-{}-{n}", std::process::id()));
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

const BASE: &str = "com.example.base";
const MID: &str = "com.example.mid";
const TOP: &str = "com.example.top";
const OFF: &str = "com.example.off";
const ALONE: &str = "com.example.alone";

fn running() -> semver::Version {
    semver::Version::parse("1.4.0").unwrap()
}

/// A package of `id` at `version` requiring each `(id, range)`.
fn package(id: &str, version: &str, requires: &[(&str, &str)]) -> Package {
    let requires: Vec<_> = requires
        .iter()
        .map(|(id, range)| json!({ "id": id, "range": range }))
        .collect();
    let manifest = json!({
        "manifest": 1, "id": id, "name": "Fixture", "version": version, "api": 1,
        "main": "dist/background.js", "permissions": ["model.read"], "requires": requires
    });
    let entries: Vec<(String, Vec<u8>)> = vec![
        ("hew-plugin.json".into(), manifest.to_string().into_bytes()),
        ("dist/background.js".into(), b"// nothing".to_vec()),
    ];
    read_package_zip(&stored_zip(&entries)).expect("the fixture parses")
}

fn install(dir: &PluginDir, package: Package) {
    let pending = store::stage(
        dir,
        package,
        InstallSource::File {
            name: "fixture.hewplugin".into(),
        },
        store::Origin::default(),
        &running(),
        1_000,
    )
    .expect("stages");
    store::commit(dir, pending, true, 2_000)
        .expect("commits")
        .expect("accepted");
}

fn enabled(dir: &PluginDir, id: &str) -> bool {
    store::installed(dir, id).unwrap().0.enabled
}

fn record_bytes(dir: &PluginDir, id: &str) -> Vec<u8> {
    std::fs::read(dir.root().join(id).join("installed.json")).unwrap()
}

#[test]
fn uninstalling_a_required_plugin_turns_off_its_dependents_and_removes_it() {
    let scratch = Scratch::new("uninstall");
    let dir = scratch.store();
    install(&dir, package(BASE, "1.0.0", &[]));
    install(&dir, package(OFF, "1.0.0", &[(BASE, "*")]));
    store::set_enabled(&dir, OFF, false).unwrap();
    install(&dir, package(MID, "1.0.0", &[(BASE, "*")]));
    install(&dir, package(TOP, "1.0.0", &[(MID, "*")]));
    install(&dir, package(ALONE, "1.0.0", &[]));
    let (off, alone) = (record_bytes(&dir, OFF), record_bytes(&dir, ALONE));

    store::uninstall(&dir, BASE).expect("removes it, turning its dependents off");

    assert_eq!(
        store::installed(&dir, BASE).unwrap_err().name(),
        "not_installed"
    );
    assert!(!enabled(&dir, MID), "a direct dependent is turned off");
    assert!(
        !enabled(&dir, TOP),
        "a dependent through another is turned off"
    );
    assert_eq!(record_bytes(&dir, OFF), off, "already off: not touched");
    assert_eq!(record_bytes(&dir, ALONE), alone);
}

/// Refused `dependency_missing`, naming `needs`, and nothing is written.
fn refused_to_turn_on(dir: &PluginDir, id: &str, needs: &str) {
    let before = record_bytes(dir, id);
    let refused = store::set_enabled(dir, id, true)
        .expect_err("a plugin without its requirement was turned on");
    assert_eq!(refused.name(), "dependency_missing");
    assert!(
        refused.explanation().contains(needs),
        "{}",
        refused.explanation()
    );
    assert_eq!(record_bytes(dir, id), before);
}

#[test]
fn a_plugin_whose_requirement_is_off_cannot_be_turned_on_until_it_is_on() {
    let scratch = Scratch::new("enable-off");
    let dir = scratch.store();
    install(&dir, package(BASE, "1.0.0", &[]));
    install(&dir, package(MID, "1.0.0", &[(BASE, "*")]));
    store::set_enabled(&dir, BASE, false).unwrap();
    refused_to_turn_on(&dir, MID, BASE);
    store::set_enabled(&dir, BASE, true).unwrap();
    store::set_enabled(&dir, MID, true).expect("its requirement is on");
    assert!(enabled(&dir, MID));
}

#[test]
fn a_plugin_whose_requirement_is_missing_cannot_be_turned_on() {
    let scratch = Scratch::new("enable-missing");
    let dir = scratch.store();
    install(&dir, package(BASE, "1.0.0", &[]));
    install(&dir, package(MID, "1.0.0", &[(BASE, "*")]));
    store::set_enabled(&dir, BASE, false).unwrap();
    store::uninstall(&dir, BASE).unwrap();
    refused_to_turn_on(&dir, MID, BASE);
}

#[test]
fn a_requirement_at_a_version_outside_the_range_does_not_count() {
    let scratch = Scratch::new("enable-range");
    let dir = scratch.store();
    install(&dir, package(BASE, "1.0.0", &[]));
    install(&dir, package(MID, "1.0.0", &[(BASE, "^1")]));
    store::set_enabled(&dir, MID, false).unwrap();
    install(&dir, package(BASE, "2.0.0", &[]));
    refused_to_turn_on(&dir, MID, BASE);
}

#[test]
fn turning_off_a_plugin_that_lacks_its_requirement_still_works() {
    let scratch = Scratch::new("disable");
    let dir = scratch.store();
    install(&dir, package(BASE, "1.0.0", &[]));
    install(&dir, package(MID, "1.0.0", &[(BASE, "^1")]));
    // An update of the requirement can leave the dependent on without it.
    install(&dir, package(BASE, "2.0.0", &[]));
    store::set_enabled(&dir, MID, false).expect("turning off is never refused");
    assert!(!enabled(&dir, MID));
}

// What the row says before the switch is pressed (`store::enable_block`).

fn block(dir: &PluginDir, id: &str) -> serde_json::Value {
    serde_json::to_value(store::enable_block(dir, id)).unwrap()
}

fn needs(names: &[&str], wrong_version: &[&str]) -> serde_json::Value {
    json!({ "reason": "needs_plugin", "names": names, "wrong_version": wrong_version })
}

#[test]
fn the_reason_a_plugin_cannot_be_turned_on_names_what_is_off_or_gone() {
    let scratch = Scratch::new("block-off");
    let dir = scratch.store();
    install(&dir, package(BASE, "1.0.0", &[]));
    install(&dir, package(MID, "1.0.0", &[(BASE, "*")]));
    store::set_enabled(&dir, MID, false).unwrap();
    assert_eq!(block(&dir, MID), serde_json::Value::Null);
    store::set_enabled(&dir, BASE, false).unwrap();
    assert_eq!(block(&dir, MID), needs(&[BASE], &[]));
    store::uninstall(&dir, BASE).unwrap();
    assert_eq!(block(&dir, MID), needs(&[BASE], &[]));
    // The cause goes away.
    install(&dir, package(BASE, "1.0.0", &[]));
    assert_eq!(block(&dir, MID), serde_json::Value::Null);
}

#[test]
fn the_reason_names_a_requirement_at_the_wrong_version_apart() {
    let scratch = Scratch::new("block-range");
    let dir = scratch.store();
    install(&dir, package(BASE, "1.0.0", &[]));
    install(&dir, package(ALONE, "1.0.0", &[]));
    install(&dir, package(MID, "1.0.0", &[(ALONE, "*"), (BASE, "^1")]));
    store::set_enabled(&dir, MID, false).unwrap();
    install(&dir, package(BASE, "2.0.0", &[]));
    assert_eq!(block(&dir, MID), needs(&[], &[BASE]));
    store::set_enabled(&dir, ALONE, false).unwrap();
    assert_eq!(block(&dir, MID), needs(&[ALONE], &[BASE]));
}

/// A plugin that is on can always be turned off, so its row holds no reason.
#[test]
fn a_plugin_that_is_on_has_no_reason() {
    let scratch = Scratch::new("block-on");
    let dir = scratch.store();
    install(&dir, package(BASE, "1.0.0", &[]));
    install(&dir, package(MID, "1.0.0", &[(BASE, "^1")]));
    install(&dir, package(BASE, "2.0.0", &[]));
    assert!(enabled(&dir, MID));
    assert_eq!(block(&dir, MID), serde_json::Value::Null);
}
