//! Manifest lines Hew never acts on (`network:` permissions and the unread
//! keys). A package holding one is refused when it is staged, while the
//! parser keeps accepting it, so that an installed copy holding one still
//! lists, runs and rolls back.
//!
//! Each fixture in `fixtures/refused/` is a manifest with one such line, and
//! its sibling `.error` the refusal name. They live here and not under
//! `plugin-manifest`'s `golden/invalid/` because the parser accepts them.

#![cfg(feature = "fs")]

mod common;

use common::*;
use plugin_host::store::{self, DevMode, FolderOutcome, Listed, PluginDir};
use plugin_host::{InstallError, InstallSource, Installed, Package, read_package_zip};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const ID: &str = "com.example.fixture";

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "hew-plugin-refused-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(std::fs::canonicalize(&dir).unwrap())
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

struct Refused {
    name: String,
    manifest: Value,
    error: String,
}

fn refused() -> Vec<Refused> {
    let root =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"))
            .join("tests/fixtures/refused");
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    paths.sort();
    assert_eq!(paths.len(), 12, "one fixture per refused line");
    paths
        .into_iter()
        .map(|p| Refused {
            name: p.file_stem().unwrap().to_string_lossy().into_owned(),
            manifest: serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap(),
            error: std::fs::read_to_string(p.with_extension("error"))
                .unwrap()
                .trim()
                .to_string(),
        })
        .collect()
}

fn with_version(manifest: &Value, version: &str) -> String {
    let mut m = manifest.clone();
    m["version"] = json!(version);
    m.to_string()
}

fn clean(version: &str) -> String {
    with_version(
        &json!({
            "manifest": 1, "id": ID, "name": "Fixture", "api": 1,
            "main": "dist/background.js", "permissions": ["model.read"]
        }),
        version,
    )
}

fn zip_of(manifest: &str) -> Vec<u8> {
    stored_zip(&[
        ("hew-plugin.json", manifest.as_bytes().to_vec()),
        ("dist/background.js", b"// x".to_vec()),
    ])
}

fn running() -> semver::Version {
    semver::Version::parse("1.4.0").unwrap()
}

fn file_source() -> InstallSource {
    InstallSource::File {
        name: "fixture.hewplugin".into(),
    }
}

fn install_from(dir: &PluginDir, package: Package, source: InstallSource) -> Installed {
    let pending = store::stage(
        dir,
        package,
        source,
        store::Origin::default(),
        &running(),
        1_000,
    )
    .expect("stages");
    store::commit(dir, pending, true, 2_000)
        .expect("commits")
        .expect("accepted")
}

fn install_clean(dir: &PluginDir, version: &str) {
    let package = read_package_zip(&zip_of(&clean(version))).expect("a clean package");
    install_from(dir, package, file_source());
}

/// Makes the copy in `folder` what an earlier build left: `manifest` as the
/// stored manifest, and the record's grant as given.
fn leave_behind(folder: &Path, manifest: &str, grant: &[&str], optional: &[&str]) {
    std::fs::write(folder.join("hew-plugin.json"), manifest).unwrap();
    std::fs::write(folder.join("files/hew-plugin.json"), manifest).unwrap();
    let path = folder.join("installed.json");
    let mut record: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    record["grant"] = json!(grant);
    record["optional_granted"] = json!(optional);
    std::fs::write(path, record.to_string()).unwrap();
}

fn holds_network(record: &Installed) -> bool {
    record
        .grant
        .iter()
        .chain(&record.optional_granted)
        .any(|p| p.as_str().starts_with("network:"))
}

#[test]
fn the_parser_still_accepts_every_refused_line() {
    for case in refused() {
        plugin_manifest::parse(&case.manifest.to_string())
            .unwrap_or_else(|e| panic!("{}: stored reads need this to parse: {e:?}", case.name));
    }
}

#[test]
fn a_package_holding_a_refused_line_is_refused_by_name() {
    let mut wrong = Vec::new();
    for case in refused() {
        match read_package_zip(&zip_of(&case.manifest.to_string())) {
            Ok(_) => wrong.push(format!("{}: accepted", case.name)),
            Err(e) if e.name() != case.error => {
                wrong.push(format!("{}: {} not {}", case.name, e.name(), case.error));
            }
            Err(e) => assert!(!e.explanation().is_empty()),
        }
    }
    assert!(wrong.is_empty(), "zip: {wrong:#?}");
}

#[test]
fn a_folder_holding_a_refused_line_is_refused_by_name() {
    let mut wrong = Vec::new();
    for case in refused() {
        let scratch = Scratch::new("folder");
        std::fs::create_dir_all(scratch.0.join("dist")).unwrap();
        std::fs::write(scratch.0.join("hew-plugin.json"), case.manifest.to_string()).unwrap();
        std::fs::write(scratch.0.join("dist/background.js"), b"x").unwrap();
        match store::read_package_dir(&scratch.0) {
            Ok(_) => wrong.push(format!("{}: accepted", case.name)),
            Err(e) if e.name() != case.error => {
                wrong.push(format!("{}: {} not {}", case.name, e.name(), case.error));
            }
            Err(_) => {}
        }
    }
    assert!(wrong.is_empty(), "folder: {wrong:#?}");
}

#[test]
fn a_developer_folder_that_gains_a_refused_line_is_not_taken_in() {
    let mut wrong = Vec::new();
    for case in refused() {
        let scratch = Scratch::new("reload");
        let dir = scratch.store();
        let src = scratch.0.join("src");
        std::fs::create_dir_all(src.join("dist")).unwrap();
        std::fs::write(src.join("hew-plugin.json"), clean("1.0.0")).unwrap();
        std::fs::write(src.join("dist/background.js"), b"x").unwrap();
        let source = InstallSource::Dir {
            path: src.to_string_lossy().into_owned(),
        };
        install_from(&dir, store::read_package_dir(&src).unwrap(), source);
        let stored = dir.root().join(ID).join("hew-plugin.json");
        let before = std::fs::read(&stored).unwrap();

        std::fs::write(src.join("hew-plugin.json"), case.manifest.to_string()).unwrap();
        let outcome =
            store::apply_folder_manifest(&dir, ID, store::folder_manifest(&src), &running())
                .unwrap();
        if !matches!(outcome, FolderOutcome::Marked(_)) {
            wrong.push(format!("{}: reload gave {outcome:?}", case.name));
            continue;
        }
        assert_eq!(std::fs::read(&stored).unwrap(), before, "{}", case.name);
        match store::read_review(&dir, ID, DevMode::On) {
            Ok(_) => wrong.push(format!("{}: review offered", case.name)),
            Err(e) if e.name() != case.error => {
                wrong.push(format!("{}: review {}", case.name, e.name()));
            }
            Err(_) => {}
        }
        assert!(store::installed(&dir, ID).is_ok(), "{}", case.name);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn an_installed_copy_holding_a_refused_line_stays_readable_and_rolls_back() {
    for case in refused() {
        let scratch = Scratch::new("stored");
        let dir = scratch.store();
        install_clean(&dir, "1.0.0");
        install_clean(&dir, "2.0.0");
        let folder = dir.root().join(ID);
        leave_behind(
            &folder,
            &with_version(&case.manifest, "2.0.0"),
            &["model.read"],
            &[],
        );
        leave_behind(
            &folder.join("previous"),
            &with_version(&case.manifest, "1.0.0"),
            &["model.read"],
            &[],
        );

        match store::list(&dir).as_slice() {
            [
                Listed::Installed {
                    previous_version, ..
                },
            ] => assert_eq!(previous_version.as_deref(), Some("1.0.0"), "{}", case.name),
            other => panic!("{}: {other:?}", case.name),
        }
        store::installed(&dir, ID).unwrap_or_else(|e| panic!("{}: {e:?}", case.name));
        store::read_file(&dir, ID, "dist/background.js", DevMode::Off)
            .unwrap_or_else(|e| panic!("{}: {e:?}", case.name));
        let back = store::rollback(&dir, ID, &running())
            .unwrap_or_else(|e| panic!("{}: {e:?}", case.name));
        assert_eq!(back.version.to_string(), "1.0.0", "{}", case.name);
        let forward = store::rollback(&dir, ID, &running())
            .unwrap_or_else(|e| panic!("{}: {e:?}", case.name));
        assert_eq!(forward.version.to_string(), "2.0.0", "{}", case.name);
    }
}

/// The manifest that was the parser's `opencutlist` golden holds most of the
/// refused lines at once.
#[test]
fn the_opencutlist_manifest_of_an_earlier_build_still_reads() {
    let text = include_str!("../../plugin-manifest/tests/golden/valid/opencutlist.json");
    let id = "com.tinyworkshop.opencutlist";
    let scratch = Scratch::new("opencutlist");
    let dir = scratch.store();
    install_clean(&dir, "1.0.0");
    let folder = dir.root().join(id);
    std::fs::rename(dir.root().join(ID), &folder).unwrap();
    leave_behind(&folder, text, &["model.read"], &[]);
    let path = folder.join("installed.json");
    let mut record: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    record["id"] = json!(id);
    std::fs::write(path, record.to_string()).unwrap();

    let (record, manifest) = store::installed(&dir, id).expect("readable");
    assert_eq!(record.id, id);
    assert_eq!(manifest.id, id);
}

#[test]
fn a_stored_network_grant_is_dropped_on_read() {
    let scratch = Scratch::new("grant");
    let dir = scratch.store();
    install_clean(&dir, "1.0.0");
    install_clean(&dir, "2.0.0");
    let folder = dir.root().join(ID);
    let manifest = json!({
        "manifest": 1, "id": ID, "name": "Fixture", "api": 1,
        "main": "dist/background.js",
        "permissions": ["model.read", "network:api.example.com"],
        "optionalPermissions": ["view", "network:opt.example.com"]
    });
    let grant = ["model.read", "network:api.example.com"];
    let optional = ["view", "network:opt.example.com"];
    leave_behind(
        &folder,
        &with_version(&manifest, "2.0.0"),
        &grant,
        &optional,
    );
    leave_behind(
        &folder.join("previous"),
        &with_version(&manifest, "1.0.0"),
        &grant,
        &optional,
    );
    let names = |v: &[plugin_manifest::PermissionName]| -> Vec<String> {
        v.iter().map(|p| p.as_str().to_string()).collect()
    };

    let (record, _) = store::installed(&dir, ID).unwrap();
    assert_eq!(names(&record.grant), ["model.read"]);
    assert_eq!(names(&record.optional_granted), ["view"]);
    match store::list(&dir).as_slice() {
        [Listed::Installed { installed, .. }] => assert!(!holds_network(installed)),
        other => panic!("{other:?}"),
    }
    assert!(!holds_network(&store::previous(&dir, ID).unwrap().0));
    let back = store::rollback(&dir, ID, &running()).unwrap();
    assert!(!holds_network(&back));
}

#[test]
fn an_update_still_holding_the_line_is_refused_and_the_installed_copy_stays() {
    for case in refused() {
        let scratch = Scratch::new("update");
        let dir = scratch.store();
        install_clean(&dir, "1.0.0");
        let folder = dir.root().join(ID);
        leave_behind(
            &folder,
            &with_version(&case.manifest, "1.0.0"),
            &["model.read"],
            &[],
        );

        let refusal = read_package_zip(&zip_of(&with_version(&case.manifest, "2.0.0")))
            .err()
            .as_ref()
            .map(InstallError::name);
        assert_eq!(refusal, Some(case.error.as_str()), "{}", case.name);
        let (record, _) = store::installed(&dir, ID).expect("still readable");
        assert_eq!(record.version.to_string(), "1.0.0", "{}", case.name);
    }
}

#[test]
fn an_update_without_the_line_replaces_an_earlier_builds_copy() {
    let scratch = Scratch::new("clean-update");
    let dir = scratch.store();
    install_clean(&dir, "1.0.0");
    let folder = dir.root().join(ID);
    let mut old: Value = serde_json::from_str(&clean("1.0.0")).unwrap();
    old["permissions"] = json!(["model.read", "network:api.example.com"]);
    old["contributes"] = json!({ "presave": true });
    leave_behind(
        &folder,
        &old.to_string(),
        &["model.read", "network:api.example.com"],
        &[],
    );
    let package = read_package_zip(&zip_of(&clean("2.0.0"))).unwrap();
    let pending = store::stage(
        &dir,
        package,
        file_source(),
        store::Origin::default(),
        &running(),
        3_000,
    )
    .expect("stages over it");
    let update = pending.consent.update.as_ref().expect("an update");
    for line in update
        .added
        .iter()
        .chain(&update.new_optional)
        .chain(&update.removed)
        .chain(&update.removed_optional)
    {
        assert!(!line.text.contains("checked by Hew"), "{line:?}");
        assert_ne!(line.text, "network", "a line with no words: {line:?}");
    }
    assert!(pending.consent.warnings.is_empty());
    let record = store::commit(&dir, pending, true, 4_000).unwrap().unwrap();
    assert!(!holds_network(&record));
}

/// A developer folder installed by an earlier build is not refused for the
/// manifest it was installed with: only one that differs is.
#[test]
fn an_unchanged_developer_folder_holding_a_refused_line_is_never_refused() {
    for case in refused() {
        let scratch = Scratch::new("unchanged");
        let dir = scratch.store();
        let src = scratch.0.join("src");
        std::fs::create_dir_all(src.join("dist")).unwrap();
        std::fs::write(src.join("hew-plugin.json"), clean("1.0.0")).unwrap();
        std::fs::write(src.join("dist/background.js"), b"x").unwrap();
        let source = InstallSource::Dir {
            path: src.to_string_lossy().into_owned(),
        };
        install_from(&dir, store::read_package_dir(&src).unwrap(), source);

        let old = with_version(&case.manifest, "1.0.0");
        std::fs::write(src.join("hew-plugin.json"), &old).unwrap();
        let folder = dir.root().join(ID);
        std::fs::write(folder.join("hew-plugin.json"), &old).unwrap();
        let reload = || {
            store::apply_folder_manifest(&dir, ID, store::folder_manifest(&src), &running())
                .unwrap()
        };
        assert_eq!(reload(), FolderOutcome::Unchanged, "{}", case.name);

        // Waiting for a review for another reason, the same manifest is
        // still read and staged.
        let path = folder.join("installed.json");
        let mut record: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        record["needs_consent"] = json!(true);
        record["needs_consent_reason"] = json!("requirements_unmet");
        std::fs::write(&path, record.to_string()).unwrap();
        let (package, source) = store::read_review(&dir, ID, DevMode::On)
            .unwrap_or_else(|e| panic!("{}: {e:?}", case.name));
        let pending = store::stage_review(&dir, package, source, &running(), 3_000)
            .unwrap_or_else(|e| panic!("{}: {e:?}", case.name));
        assert!(
            pending
                .consent
                .permissions
                .iter()
                .chain(&pending.consent.optional)
                .all(|l| !l.name.starts_with("network:")),
            "{}",
            case.name
        );
        let record = store::commit_review(&dir, pending, 4_000).unwrap();
        assert!(!holds_network(&record), "{}", case.name);
    }
}

#[test]
fn a_stored_network_permission_is_never_offered() {
    let scratch = Scratch::new("offer");
    let dir = scratch.store();
    install_clean(&dir, "1.0.0");
    let manifest = json!({
        "manifest": 1, "id": ID, "name": "Fixture", "api": 1,
        "main": "dist/background.js",
        "permissions": ["model.read", "network:api.example.com"],
        "optionalPermissions": ["view", "network:opt.example.com"]
    });
    leave_behind(
        &dir.root().join(ID),
        &with_version(&manifest, "1.0.0"),
        &["model.read"],
        &[],
    );

    let (_, stored) = store::installed(&dir, ID).unwrap();
    assert!(
        stored
            .permissions
            .iter()
            .chain(&stored.optional_permissions)
            .all(|p| !p.as_str().starts_with("network:"))
    );
    // What the grant sheet offers is what the stored manifest names, so the
    // permission cannot be granted: it is as undeclared as any other.
    let p = |name: &str| plugin_manifest::PermissionName::parse(name).unwrap();
    let refused = store::set_grant(
        &dir,
        ID,
        vec![p("model.read")],
        vec![p("network:opt.example.com")],
    )
    .expect_err("not declared");
    assert_eq!(refused.name(), "unknown_permission");
}
