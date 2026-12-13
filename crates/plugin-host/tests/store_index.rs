//! What the plugin index adds to the on-disk store: where a staged package
//! came from, the `blocked` field of a record, and what a block does to the
//! store's operations.

#![cfg(all(hew_preview, feature = "fs"))]

mod common;

use common::*;
use plugin_host::store::{self, DevMode, Origin, PluginDir};
use plugin_host::{Blocked, InstallError, InstallSource, Installed, Package, read_package_zip};
use plugin_manifest::PermissionName;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// A scratch folder removed when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("hew-plugin-index-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(std::fs::canonicalize(dir).unwrap())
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
const DEPENDENT: &str = "com.example.dependent";
const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const SHA_2: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const COMMIT_2: &str = "89abcdef0123456789abcdef0123456789abcdef";

fn running() -> semver::Version {
    semver::Version::parse("1.4.0").unwrap()
}

fn package_for(id: &str, version: &str, extra: Value) -> Package {
    let mut m = json!({
        "manifest": 1, "id": id, "name": "Fixture", "version": version, "api": 1,
        "main": "dist/background.js", "permissions": ["model.read"],
        "optionalPermissions": ["view"]
    });
    for (k, v) in extra.as_object().unwrap() {
        m[k] = v.clone();
    }
    let entries: Vec<(String, Vec<u8>)> = vec![
        ("hew-plugin.json".into(), m.to_string().into_bytes()),
        (
            "dist/background.js".into(),
            format!("// {version}").into_bytes(),
        ),
    ];
    read_package_zip(&stored_zip(&entries)).expect("the fixture parses")
}

fn package(version: &str) -> Package {
    package_for(ID, version, json!({}))
}

fn file_source() -> InstallSource {
    InstallSource::File {
        name: "fixture.hewplugin".into(),
    }
}

fn index_source() -> InstallSource {
    InstallSource::Index {
        id: ID.into(),
        url: "github:acme/hew-plugins".into(),
    }
}

fn origin(sha: &str, commit: &str) -> Origin {
    Origin {
        package_sha256: Some(sha.into()),
        index_commit: Some(commit.into()),
    }
}

fn stage_with(
    dir: &PluginDir,
    package: Package,
    source: InstallSource,
    origin: Origin,
) -> store::Pending {
    store::stage(dir, package, source, origin, &running(), 1_000).expect("stages")
}

fn commit(dir: &PluginDir, pending: store::Pending) -> Installed {
    store::commit(dir, pending, true, 2_000)
        .expect("commits")
        .expect("accepted")
}

fn install(dir: &PluginDir, package: Package) -> Installed {
    commit(
        dir,
        stage_with(dir, package, file_source(), Origin::default()),
    )
}

fn record_path(dir: &PluginDir, id: &str) -> PathBuf {
    dir.root().join(id).join("installed.json")
}

fn on_disk(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

/// Writes one extra field into the installed record, as it would be on disk,
/// without going through the store.
fn put_extra(dir: &PluginDir, id: &str, key: &str, value: Value) {
    let path = record_path(dir, id);
    let mut record = on_disk(&path);
    record[key] = value;
    std::fs::write(path, serde_json::to_vec_pretty(&record).unwrap()).unwrap();
}

fn drop_extra(dir: &PluginDir, id: &str, key: &str) {
    let path = record_path(dir, id);
    let mut record = on_disk(&path);
    record.as_object_mut().unwrap().remove(key);
    std::fs::write(path, serde_json::to_vec_pretty(&record).unwrap()).unwrap();
}

fn whole_id_block() -> Value {
    json!({ "reason": "It sends data somewhere." })
}

fn version_block(version: &str) -> Value {
    json!({ "reason": "This version is broken.", "version": version })
}

fn record(dir: &PluginDir, id: &str) -> Installed {
    store::installed(dir, id).expect("installed").0
}

fn names(names: &[&str]) -> Vec<PermissionName> {
    names
        .iter()
        .map(|n| PermissionName::parse(n).unwrap())
        .collect()
}

// ---------------------------------------------------------------- I32, I33

#[test]
fn an_index_install_records_the_source_the_hash_and_the_commit() {
    let scratch = Scratch::new("origin");
    let dir = scratch.store();
    let pending = stage_with(&dir, package("1.0.0"), index_source(), origin(SHA, COMMIT));
    assert_eq!(
        pending.origin,
        origin(SHA, COMMIT),
        "the pending carries it"
    );
    let record = commit(&dir, pending);
    assert_eq!(record.source, index_source());
    assert_eq!(record.extra.get("package_sha256"), Some(&json!(SHA)));
    assert_eq!(record.extra.get("index_commit"), Some(&json!(COMMIT)));
    let written = on_disk(&record_path(&dir, ID));
    assert_eq!(written["package_sha256"], SHA);
    assert_eq!(written["index_commit"], COMMIT);
    assert_eq!(
        written["source"],
        json!({ "kind": "index", "id": ID, "url": "github:acme/hew-plugins" })
    );
}

#[test]
fn a_file_install_records_the_hash_and_no_commit() {
    let scratch = Scratch::new("origin-file");
    let dir = scratch.store();
    let origin = Origin {
        package_sha256: Some(SHA.into()),
        index_commit: None,
    };
    let record = commit(
        &dir,
        stage_with(&dir, package("1.0.0"), file_source(), origin),
    );
    assert_eq!(record.extra.get("package_sha256"), Some(&json!(SHA)));
    assert!(!record.extra.contains_key("index_commit"));
}

#[test]
fn an_empty_origin_writes_neither_field() {
    let scratch = Scratch::new("origin-none");
    let dir = scratch.store();
    let record = install(&dir, package("1.0.0"));
    assert!(!record.extra.contains_key("package_sha256"));
    assert!(!record.extra.contains_key("index_commit"));
}

// --------------------------------------------------------------------- I35

#[test]
fn an_update_writes_its_own_origin_over_the_previous_one() {
    let scratch = Scratch::new("copy-new");
    let dir = scratch.store();
    commit(
        &dir,
        stage_with(&dir, package("1.0.0"), index_source(), origin(SHA, COMMIT)),
    );
    let record = commit(
        &dir,
        stage_with(
            &dir,
            package("2.0.0"),
            index_source(),
            origin(SHA_2, COMMIT_2),
        ),
    );
    assert_eq!(record.extra.get("package_sha256"), Some(&json!(SHA_2)));
    assert_eq!(record.extra.get("index_commit"), Some(&json!(COMMIT_2)));
}

#[test]
fn an_update_never_copies_the_three_fields_and_keeps_other_extras() {
    let scratch = Scratch::new("copy-none");
    let dir = scratch.store();
    install(&dir, package("1.0.0"));
    put_extra(&dir, ID, "package_sha256", json!(SHA));
    put_extra(&dir, ID, "index_commit", json!(COMMIT));
    put_extra(&dir, ID, "blocked", version_block("1.0.0"));
    put_extra(&dir, ID, "from_a_newer_hew", json!({ "a": 1 }));
    let record = install(&dir, package("2.0.0"));
    for key in ["blocked", "package_sha256", "index_commit"] {
        assert!(!record.extra.contains_key(key), "{key} was copied");
        assert!(on_disk(&record_path(&dir, ID)).get(key).is_none(), "{key}");
    }
    assert_eq!(
        record.extra.get("from_a_newer_hew"),
        Some(&json!({ "a": 1 }))
    );
}

#[test]
fn a_rollback_from_a_blocked_version_leaves_no_block_on_the_record() {
    let scratch = Scratch::new("copy-rollback");
    let dir = scratch.store();
    install(&dir, package("1.0.0"));
    // A block left on 1.0.0, which goes to `previous/` with it.
    put_extra(&dir, ID, "blocked", whole_id_block());
    install(&dir, package("2.0.0"));
    put_extra(&dir, ID, "blocked", version_block("2.0.0"));
    let back = store::rollback(&dir, ID, &running()).expect("rolls back");
    assert_eq!(back.version.to_string(), "1.0.0");
    assert!(!back.extra.contains_key("blocked"));
    assert!(on_disk(&record_path(&dir, ID)).get("blocked").is_none());
}

// --------------------------------------------------------------------- I34

fn blocked(version: Option<&str>, link: Option<&str>) -> Blocked {
    Blocked {
        reason: "It sends data somewhere.".into(),
        link: link.map(Into::into),
        version: version.map(Into::into),
    }
}

#[test]
fn set_blocked_writes_every_part_of_a_version_block() {
    let scratch = Scratch::new("set-version");
    let dir = scratch.store();
    install(&dir, package("1.0.0"));
    let block = blocked(Some("1.0.0"), Some("https://example.com/why"));
    assert_eq!(store::set_blocked(&dir, ID, Some(block)), Ok(true));
    assert_eq!(
        on_disk(&record_path(&dir, ID))["blocked"],
        json!({
            "reason": "It sends data somewhere.",
            "link": "https://example.com/why",
            "version": "1.0.0"
        })
    );
    assert!(record(&dir, ID).extra.contains_key("blocked"));
}

#[test]
fn set_blocked_leaves_out_an_absent_version_and_link() {
    let scratch = Scratch::new("set-whole");
    let dir = scratch.store();
    install(&dir, package("1.0.0"));
    store::set_blocked(&dir, ID, Some(blocked(None, None))).unwrap();
    assert_eq!(
        on_disk(&record_path(&dir, ID))["blocked"],
        json!({ "reason": "It sends data somewhere." })
    );
}

#[test]
fn set_blocked_replaces_then_clears_and_says_whether_anything_changed() {
    let scratch = Scratch::new("set-clear");
    let dir = scratch.store();
    install(&dir, package("1.0.0"));
    put_extra(&dir, ID, "from_a_newer_hew", json!(7));
    let before = record(&dir, ID);

    assert_eq!(store::set_blocked(&dir, ID, None), Ok(false));
    assert_eq!(
        store::set_blocked(&dir, ID, Some(blocked(Some("1.0.0"), None))),
        Ok(true)
    );
    assert_eq!(
        store::set_blocked(&dir, ID, Some(blocked(Some("1.0.0"), None))),
        Ok(false),
        "the same block again changes nothing"
    );
    assert_eq!(
        store::set_blocked(&dir, ID, Some(blocked(None, None))),
        Ok(true)
    );
    assert!(on_disk(&record_path(&dir, ID))["blocked"]["version"].is_null());
    assert_eq!(store::set_blocked(&dir, ID, None), Ok(true));
    assert!(on_disk(&record_path(&dir, ID)).get("blocked").is_none());
    assert_eq!(record(&dir, ID), before, "nothing else was touched");
}

#[test]
fn set_blocked_refuses_a_plugin_that_is_not_installed() {
    let scratch = Scratch::new("set-missing");
    let dir = scratch.store();
    assert_eq!(
        store::set_blocked(&dir, ID, Some(blocked(None, None))),
        Err(InstallError::NotInstalled(ID.into()))
    );
    assert!(!dir.root().join(ID).exists());
}

// --------------------------------------------------------------------- I36

#[test]
fn a_block_applied_while_the_sheet_is_open_does_not_fail_the_commit() {
    let scratch = Scratch::new("stale-applied");
    let dir = scratch.store();
    install(&dir, package("1.0.0"));
    let pending = stage_with(&dir, package("2.0.0"), file_source(), Origin::default());
    put_extra(&dir, ID, "blocked", version_block("1.0.0"));
    let record = commit(&dir, pending);
    assert_eq!(record.version.to_string(), "2.0.0");
    assert!(!record.extra.contains_key("blocked"));
}

#[test]
fn a_block_cleared_while_the_sheet_is_open_does_not_fail_the_commit() {
    let scratch = Scratch::new("stale-cleared");
    let dir = scratch.store();
    install(&dir, package("1.0.0"));
    put_extra(&dir, ID, "blocked", whole_id_block());
    let pending = stage_with(&dir, package("2.0.0"), file_source(), Origin::default());
    drop_extra(&dir, ID, "blocked");
    assert_eq!(commit(&dir, pending).version.to_string(), "2.0.0");
}

#[test]
fn a_block_does_not_hide_another_change_to_the_record() {
    let scratch = Scratch::new("stale-other");
    let dir = scratch.store();
    install(&dir, package("1.0.0"));
    for (key, value) in [
        ("enabled", json!(false)),
        ("package_sha256", json!(SHA)),
        ("from_a_newer_hew", json!(1)),
    ] {
        let pending = stage_with(&dir, package("2.0.0"), file_source(), Origin::default());
        put_extra(&dir, ID, "blocked", whole_id_block());
        put_extra(&dir, ID, key, value);
        assert_eq!(
            store::commit(&dir, pending, true, 2_000),
            Err(InstallError::PendingStale),
            "{key}"
        );
    }
}

#[test]
fn a_block_applied_while_a_review_is_open_does_not_fail_the_commit() {
    let scratch = Scratch::new("stale-review");
    let dir = scratch.store();
    let src = scratch.0.join("src");
    std::fs::create_dir_all(src.join("dist")).unwrap();
    let manifest = |version: &str, permissions: &[&str]| {
        json!({
            "manifest": 1, "id": ID, "name": "Folder", "version": version, "api": 1,
            "main": "dist/background.js", "permissions": permissions
        })
        .to_string()
    };
    std::fs::write(
        src.join("hew-plugin.json"),
        manifest("1.0.0", &["model.read"]),
    )
    .unwrap();
    std::fs::write(src.join("dist/background.js"), b"// folder").unwrap();
    let source = InstallSource::Dir {
        path: src.to_string_lossy().into_owned(),
    };
    commit(
        &dir,
        stage_with(
            &dir,
            store::read_package_dir(&src).unwrap(),
            source,
            Origin::default(),
        ),
    );
    std::fs::write(src.join("hew-plugin.json"), manifest("1.1.0", &["view"])).unwrap();
    let found = store::read_file(&dir, ID, "hew-plugin.json", DevMode::On);
    store::apply_folder_manifest(&dir, ID, found, &running()).unwrap();
    let (package, source) = store::read_review(&dir, ID, DevMode::On).unwrap();
    let pending = store::stage_review(&dir, package, source, &running(), 3_000).unwrap();
    put_extra(&dir, ID, "blocked", whole_id_block());
    let record = store::commit_review(&dir, pending, 3_001).expect("commits the review");
    assert_eq!(record.version.to_string(), "1.1.0");
}

// --------------------------------------------------------------------- I37

fn refused_as_blocked(error: InstallError, reason: &str) {
    assert_eq!(error.name(), "install_blocked", "{error}");
    assert!(
        error.explanation().contains(reason),
        "the person reads why: {}",
        error.explanation()
    );
}

#[test]
fn a_blocked_plugin_cannot_be_turned_on_but_can_be_turned_off() {
    for (tag, block) in [
        ("on-whole", whole_id_block()),
        ("on-version", version_block("1.0.0")),
    ] {
        let scratch = Scratch::new(tag);
        let dir = scratch.store();
        install(&dir, package("1.0.0"));
        let reason = block["reason"].as_str().unwrap().to_string();
        put_extra(&dir, ID, "blocked", block);

        let (off, _) = store::set_enabled(&dir, ID, false).expect("turning off is allowed");
        assert!(!off.enabled);
        assert!(off.extra.contains_key("blocked"));

        let before = std::fs::read(record_path(&dir, ID)).unwrap();
        refused_as_blocked(
            store::set_enabled(&dir, ID, true).expect_err("turning on is refused"),
            &reason,
        );
        assert_eq!(std::fs::read(record_path(&dir, ID)).unwrap(), before);
    }
}

#[test]
fn a_plugin_whose_block_is_cleared_can_be_turned_on_again() {
    let scratch = Scratch::new("on-again");
    let dir = scratch.store();
    install(&dir, package("1.0.0"));
    put_extra(&dir, ID, "blocked", whole_id_block());
    store::set_enabled(&dir, ID, false).unwrap();
    assert!(store::set_enabled(&dir, ID, true).is_err());
    drop_extra(&dir, ID, "blocked");
    assert!(store::set_enabled(&dir, ID, true).unwrap().0.enabled);
}

#[test]
fn turning_off_a_blocked_plugin_still_turns_off_what_requires_it() {
    let scratch = Scratch::new("off-cascade");
    let dir = scratch.store();
    install(&dir, package("1.0.0"));
    install(
        &dir,
        package_for(
            DEPENDENT,
            "1.0.0",
            json!({ "requires": [{ "id": ID, "range": "^1" }] }),
        ),
    );
    put_extra(&dir, ID, "blocked", whole_id_block());
    // The dependent itself is not blocked.
    assert!(store::set_enabled(&dir, DEPENDENT, true).unwrap().0.enabled);
    let (_, also) = store::set_enabled(&dir, ID, false).unwrap();
    assert_eq!(also, [DEPENDENT]);
    assert!(!record(&dir, DEPENDENT).enabled);
}

#[test]
fn a_blocked_plugins_grant_cannot_be_changed() {
    let scratch = Scratch::new("grant");
    let dir = scratch.store();
    install(&dir, package("1.0.0"));
    put_extra(&dir, ID, "blocked", whole_id_block());
    let before = std::fs::read(record_path(&dir, ID)).unwrap();
    for (grant, optional) in [
        (names(&["model.read"]), names(&["view"])),
        (names(&[]), names(&[])),
    ] {
        refused_as_blocked(
            store::set_grant(&dir, ID, grant, optional).expect_err("refused"),
            "It sends data somewhere.",
        );
    }
    assert_eq!(std::fs::read(record_path(&dir, ID)).unwrap(), before);

    drop_extra(&dir, ID, "blocked");
    let record =
        store::set_grant(&dir, ID, names(&["model.read"]), names(&["view"])).expect("allowed");
    assert_eq!(record.optional_granted, names(&["view"]));
}
