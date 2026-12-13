//! `hew-cli library index` writes the `plugins` array of `hew.json` from the
//! `.hewplugin` packages in the folder (INDEX-PLAN I26). Written before the
//! change: every `cfg(hew_preview)` spec here fails at runtime with
//! `HEW_PREVIEW=1`, because the subcommand does not yet read packages.
//!
//! A production `hew-cli` (no `HEW_PREVIEW`) leaves `plugins` exactly as it
//! was: the one spec outside `cfg(hew_preview)` pins that.
//!
//! Fixtures are real store-only packages built here with the `zip` crate:
//! a manifest (`hew-plugin.json`) and one `dist/background.js`, the shape
//! `crates/plugin-host/tests/common` builds. Items (`.hew`) are not needed:
//! the plugin entries do not depend on them.

#![cfg_attr(not(hew_preview), allow(dead_code))]

use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

// ------------------------------------------------------------- fixtures

/// A 1x1 PNG whose chunk CRCs were checked.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0xDA, 0x63, 0x64, 0x60, 0xF8, 0x5F,
    0x0F, 0x00, 0x02, 0x87, 0x01, 0x80, 0xEB, 0x47, 0xBA, 0x92, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

fn scratch_dir(tag: &str) -> PathBuf {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "hew-cli-libindex-plugins-{tag}-{}-{}",
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The manifest of a package: `manifest`, `id`, `name`, `version`, `api`,
/// `main` and `permissions`, as the package reader expects.
fn manifest(id: &str, version: &str) -> Vec<u8> {
    serde_json::json!({
        "manifest": 1,
        "id": id,
        "name": "Fixture",
        "version": version,
        "api": 1,
        "main": "dist/background.js",
        "permissions": [],
    })
    .to_string()
    .into_bytes()
}

/// A store-only `.hewplugin` package's bytes.
fn package_bytes(id: &str, version: &str) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    w.start_file("hew-plugin.json", options).unwrap();
    w.write_all(&manifest(id, version)).unwrap();
    w.start_file("dist/background.js", options).unwrap();
    w.write_all(b"// empty").unwrap();
    w.finish().unwrap().into_inner()
}

/// Writes `<folder>/<rel>` as a package with the given manifest id and
/// version. Returns the bytes written.
fn write_package(folder: &Path, rel: &str, id: &str, version: &str) -> Vec<u8> {
    let path = folder.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let bytes = package_bytes(id, version);
    std::fs::write(&path, &bytes).unwrap();
    bytes
}

/// A folder with three packages and one PNG icon:
/// `alpha.hewplugin` (`com.example.alpha` 1.2.0) with `alpha.png` beside it,
/// `beta.hewplugin` (`com.example.beta` 0.3.1) with no icon,
/// `Sub/delta.hewplugin` (`com.example.delta` 2.0.0) with `Sub/delta.png`.
fn folder() -> PathBuf {
    let dir = scratch_dir("folder");
    write_package(&dir, "alpha.hewplugin", "com.example.alpha", "1.2.0");
    write_package(&dir, "beta.hewplugin", "com.example.beta", "0.3.1");
    write_package(&dir, "Sub/delta.hewplugin", "com.example.delta", "2.0.0");
    std::fs::write(dir.join("alpha.png"), PNG).unwrap();
    std::fs::write(dir.join("Sub/delta.png"), PNG).unwrap();
    dir
}

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hew-cli"))
        .args(args)
        .env_remove("HEW_LIBRARY_DIR")
        .output()
        .expect("hew-cli runs")
}

fn index(folder: &Path, extra: &[&str]) -> Output {
    let mut args = vec!["library", "index", folder.to_str().unwrap()];
    args.extend_from_slice(extra);
    cli(&args)
}

fn text(o: &Output) -> String {
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn ok(o: &Output) {
    assert!(
        o.status.success(),
        "expected success, got {:?}: {}",
        o.status,
        text(o)
    );
}

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn index_json(folder: &Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(folder.join("hew.json")).expect("hew.json written"))
        .unwrap()
}

/// The `plugins` entry whose `package` is `package`.
#[cfg(hew_preview)]
fn entry<'a>(doc: &'a serde_json::Value, package: &str) -> &'a serde_json::Value {
    doc["plugins"]
        .as_array()
        .expect("plugins is an array")
        .iter()
        .find(|e| e["package"] == package)
        .unwrap_or_else(|| panic!("no plugins entry for {package}: {doc}"))
}

#[cfg(hew_preview)]
fn packages(doc: &serde_json::Value) -> Vec<String> {
    let mut v: Vec<String> = doc["plugins"]
        .as_array()
        .expect("plugins is an array")
        .iter()
        .map(|e| e["package"].as_str().unwrap().to_string())
        .collect();
    v.sort();
    v
}

// ------------------------------------------------- preview specs (I26)

#[cfg(hew_preview)]
#[test]
fn each_package_gets_one_entry_with_manifest_id_version_and_hash() {
    let dir = folder();
    let alpha = std::fs::read(dir.join("alpha.hewplugin")).unwrap();
    let beta = std::fs::read(dir.join("beta.hewplugin")).unwrap();
    let delta = std::fs::read(dir.join("Sub/delta.hewplugin")).unwrap();
    ok(&index(&dir, &["--name", "Test"]));
    let doc = index_json(&dir);
    assert_eq!(
        packages(&doc),
        ["Sub/delta.hewplugin", "alpha.hewplugin", "beta.hewplugin"],
        "{doc}"
    );
    assert_eq!(doc["plugins"].as_array().unwrap().len(), 3);

    // The id and version come from the manifest, not the file name.
    let a = entry(&doc, "alpha.hewplugin");
    assert_eq!(a["id"], "com.example.alpha", "{a}");
    assert_eq!(a["version"], "1.2.0", "{a}");
    assert_eq!(a["sha256"], sha(&alpha).as_str(), "{a}");
    assert_eq!(a["bytes"], alpha.len() as u64, "{a}");
    assert_eq!(a["hew"], 1, "{a}");

    let b = entry(&doc, "beta.hewplugin");
    assert_eq!(b["id"], "com.example.beta", "{b}");
    assert_eq!(b["version"], "0.3.1", "{b}");
    assert_eq!(b["sha256"], sha(&beta).as_str(), "{b}");
    assert_eq!(b["bytes"], beta.len() as u64, "{b}");
    assert_eq!(b["hew"], 1, "{b}");

    let d = entry(&doc, "Sub/delta.hewplugin");
    assert_eq!(d["id"], "com.example.delta", "{d}");
    assert_eq!(d["version"], "2.0.0", "{d}");
    assert_eq!(d["sha256"], sha(&delta).as_str(), "{d}");
    assert_eq!(d["bytes"], delta.len() as u64, "{d}");
    assert_eq!(d["hew"], 1, "{d}");
}

#[cfg(hew_preview)]
#[test]
fn a_png_with_the_package_base_name_beside_it_becomes_the_icon() {
    let dir = folder();
    ok(&index(&dir, &["--name", "Test"]));
    let doc = index_json(&dir);
    // alpha.hewplugin has alpha.png beside it: the icon is its relative path.
    assert_eq!(entry(&doc, "alpha.hewplugin")["icon"], "alpha.png");
    // The icon's folder is the package's folder, so a nested pair works too.
    assert_eq!(entry(&doc, "Sub/delta.hewplugin")["icon"], "Sub/delta.png");
    // beta has no PNG beside it: no icon key, or a null one.
    let beta = entry(&doc, "beta.hewplugin");
    assert!(beta.get("icon").is_none_or(|v| v.is_null()), "{beta}");
}

#[cfg(hew_preview)]
#[test]
fn a_png_without_a_package_of_its_base_name_is_not_an_entry_or_icon() {
    let dir = folder();
    // A PNG with no matching package, and a PNG whose name differs from the
    // package it sits beside (beta.hewplugin has no beta.png).
    std::fs::write(dir.join("gamma.png"), PNG).unwrap();
    std::fs::write(dir.join("other-art.png"), PNG).unwrap();
    ok(&index(&dir, &["--name", "Test"]));
    let doc = index_json(&dir);
    assert_eq!(
        packages(&doc),
        ["Sub/delta.hewplugin", "alpha.hewplugin", "beta.hewplugin"],
        "a PNG alone makes no entry: {doc}"
    );
    let beta = entry(&doc, "beta.hewplugin");
    assert!(
        beta.get("icon").is_none_or(|v| v.is_null()),
        "other-art.png is not beta's icon: {beta}"
    );
}

#[cfg(hew_preview)]
#[test]
fn a_dotfile_package_is_not_indexed() {
    let dir = folder();
    write_package(&dir, ".hidden.hewplugin", "com.example.hidden", "1.0.0");
    write_package(&dir, ".git/inside.hewplugin", "com.example.git", "1.0.0");
    ok(&index(&dir, &["--name", "Test"]));
    let doc = index_json(&dir);
    assert_eq!(
        packages(&doc),
        ["Sub/delta.hewplugin", "alpha.hewplugin", "beta.hewplugin"],
        "{doc}"
    );
}

#[cfg(hew_preview)]
#[test]
fn a_package_removed_from_the_folder_is_dropped_on_rerun() {
    let dir = folder();
    ok(&index(&dir, &["--name", "Test"]));
    std::fs::remove_file(dir.join("beta.hewplugin")).unwrap();
    ok(&index(&dir, &[]));
    let doc = index_json(&dir);
    assert_eq!(
        packages(&doc),
        ["Sub/delta.hewplugin", "alpha.hewplugin"],
        "{doc}"
    );
}

#[cfg(hew_preview)]
#[test]
fn an_existing_entry_for_a_package_not_in_the_folder_is_dropped() {
    let dir = folder();
    // A hew.json that names a package never on disk, and a stale entry for
    // alpha with a wrong hash.
    let mut doc = serde_json::json!({
        "hew": 1, "name": "Test", "items": [],
        "plugins": [
            { "id": "com.example.ghost", "version": "9.9.9", "package": "ghost.hewplugin",
              "sha256": "00".repeat(32), "bytes": 1, "hew": 1 },
            { "id": "com.example.alpha", "version": "1.2.0", "package": "alpha.hewplugin",
              "sha256": "00".repeat(32), "bytes": 1, "hew": 1 },
        ],
    });
    std::fs::write(dir.join("hew.json"), serde_json::to_vec(&doc).unwrap()).unwrap();
    ok(&index(&dir, &[]));
    doc = index_json(&dir);
    assert!(
        doc["plugins"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["package"] != "ghost.hewplugin"),
        "ghost.hewplugin is dropped: {doc}"
    );
    let alpha = entry(&doc, "alpha.hewplugin");
    assert_eq!(
        alpha["sha256"],
        sha(&std::fs::read(dir.join("alpha.hewplugin")).unwrap()).as_str(),
        "the entry is rebuilt from the folder, not kept: {alpha}"
    );
}

#[cfg(hew_preview)]
#[test]
fn a_changed_package_gets_its_new_version_and_hash_on_rerun() {
    let dir = folder();
    ok(&index(&dir, &["--name", "Test"]));
    let new_bytes = write_package(&dir, "alpha.hewplugin", "com.example.alpha", "1.3.0");
    ok(&index(&dir, &[]));
    let doc = index_json(&dir);
    let a = entry(&doc, "alpha.hewplugin");
    assert_eq!(a["version"], "1.3.0", "{a}");
    assert_eq!(a["sha256"], sha(&new_bytes).as_str(), "{a}");
    assert_eq!(a["bytes"], new_bytes.len() as u64, "{a}");
}

#[cfg(hew_preview)]
#[test]
fn two_packages_with_one_id_are_an_error_and_hew_json_is_not_written_over() {
    let dir = folder();
    ok(&index(&dir, &["--name", "Test"]));
    let before = std::fs::read(dir.join("hew.json")).unwrap();
    // A second package claiming alpha's id, under another name.
    write_package(&dir, "alpha-copy.hewplugin", "com.example.alpha", "1.2.0");
    let out = index(&dir, &[]);
    assert!(!out.status.success(), "{}", text(&out));
    let t = text(&out);
    assert!(t.contains("com.example.alpha"), "names the id: {t}");
    assert_eq!(
        std::fs::read(dir.join("hew.json")).unwrap(),
        before,
        "hew.json untouched when the index is refused"
    );
}

#[cfg(hew_preview)]
#[test]
fn a_folder_of_packages_and_no_items_indexes_its_plugins() {
    let dir = scratch_dir("plugins-only");
    write_package(&dir, "solo.hewplugin", "com.example.solo", "1.0.0");
    ok(&index(&dir, &["--name", "Only Plugins"]));
    let doc = index_json(&dir);
    assert_eq!(doc["items"].as_array().unwrap().len(), 0, "{doc}");
    assert_eq!(packages(&doc), ["solo.hewplugin"], "{doc}");
    assert_eq!(entry(&doc, "solo.hewplugin")["id"], "com.example.solo");
}

#[cfg(hew_preview)]
#[test]
fn rerunning_on_an_unchanged_folder_with_packages_is_byte_identical() {
    let dir = folder();
    ok(&index(&dir, &["--name", "Test"]));
    assert_eq!(
        packages(&index_json(&dir)).len(),
        3,
        "the entries are there"
    );
    let first = std::fs::read(dir.join("hew.json")).unwrap();
    ok(&index(&dir, &[]));
    assert_eq!(std::fs::read(dir.join("hew.json")).unwrap(), first);
}

#[cfg(hew_preview)]
#[test]
fn the_written_plugins_reparse_with_the_sources_crate() {
    let dir = folder();
    ok(&index(&dir, &["--name", "Test"]));
    let bytes = std::fs::read(dir.join("hew.json")).unwrap();
    let parsed = sources::parse_index(&bytes).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(parsed.plugins.len(), 3);
    let alpha = parsed
        .plugins
        .iter()
        .find(|p| p.package == "alpha.hewplugin")
        .expect("alpha is indexed");
    assert_eq!(alpha.id, "com.example.alpha");
    assert_eq!(alpha.version, "1.2.0");
    assert_eq!(alpha.hew, 1);
    assert_eq!(alpha.icon.as_deref(), Some("alpha.png"));
}

// ------------------------------------------- production build (no preview)

// ------------------------------------- --check covers plugin entries (Q8)

/// `--check` after an index was written: passes while the folder and the
/// index agree, which is the baseline every refusal below starts from.
#[cfg(hew_preview)]
#[test]
fn check_passes_on_a_folder_the_index_matches() {
    let dir = folder();
    ok(&index(&dir, &["--name", "Test"]));
    ok(&index(&dir, &["--check"]));
}

/// Asserts `--check` refuses, and that its output names `needle`.
#[cfg(hew_preview)]
fn assert_check_refuses(dir: &Path, needle: &str) {
    let out = index(dir, &["--check"]);
    let t = text(&out);
    assert!(!out.status.success(), "--check passed: {t}");
    assert!(t.contains(needle), "no {needle:?} in: {t}");
    assert!(t.contains("out of date"), "{t}");
}

#[cfg(hew_preview)]
#[test]
fn check_refuses_a_package_added_to_the_folder() {
    let dir = folder();
    ok(&index(&dir, &["--name", "Test"]));
    write_package(&dir, "gamma.hewplugin", "com.example.gamma", "1.0.0");
    assert_check_refuses(&dir, "gamma.hewplugin");
}

#[cfg(hew_preview)]
#[test]
fn check_refuses_a_package_whose_version_changed() {
    let dir = folder();
    ok(&index(&dir, &["--name", "Test"]));
    write_package(&dir, "alpha.hewplugin", "com.example.alpha", "1.3.0");
    assert_check_refuses(&dir, "alpha.hewplugin");
}

#[cfg(hew_preview)]
#[test]
fn check_refuses_a_package_removed_from_the_folder() {
    let dir = folder();
    ok(&index(&dir, &["--name", "Test"]));
    std::fs::remove_file(dir.join("beta.hewplugin")).unwrap();
    assert_check_refuses(&dir, "beta.hewplugin");
}

#[cfg(hew_preview)]
#[test]
fn check_refuses_a_stale_plugin_entry_in_the_index() {
    let dir = folder();
    ok(&index(&dir, &["--name", "Test"]));
    let mut doc = index_json(&dir);
    for e in doc["plugins"].as_array_mut().unwrap() {
        if e["package"] == "alpha.hewplugin" {
            e["sha256"] = serde_json::json!("00".repeat(32));
        }
    }
    std::fs::write(dir.join("hew.json"), serde_json::to_vec(&doc).unwrap()).unwrap();
    assert_check_refuses(&dir, "alpha.hewplugin");
}

#[cfg(hew_preview)]
#[test]
fn check_refuses_an_icon_removed_from_beside_its_package() {
    let dir = folder();
    ok(&index(&dir, &["--name", "Test"]));
    std::fs::remove_file(dir.join("alpha.png")).unwrap();
    assert_check_refuses(&dir, "alpha.png");
}

#[cfg(hew_preview)]
#[test]
fn check_refuses_an_icon_that_is_no_longer_a_png() {
    let dir = folder();
    ok(&index(&dir, &["--name", "Test"]));
    std::fs::write(dir.join("alpha.png"), b"not a png").unwrap();
    assert_check_refuses(&dir, "alpha.png");
}

/// Without `HEW_PREVIEW=1` the subcommand does not read packages, so an
/// existing `plugins` array is carried over untouched and no entry is added
/// for a package in the folder.
#[cfg(not(hew_preview))]
#[test]
fn a_production_index_leaves_plugins_as_they_were() {
    let dir = scratch_dir("production");
    write_package(&dir, "alpha.hewplugin", "com.example.alpha", "1.2.0");
    let kept = serde_json::json!({
        "id": "com.example.kept", "version": "0.1.0", "package": "kept.hewplugin",
        "sha256": "ab".repeat(32), "bytes": 7, "hew": 1,
    });
    std::fs::write(
        dir.join("hew.json"),
        serde_json::to_vec(&serde_json::json!({
            "hew": 1, "name": "Test", "items": [], "plugins": [kept.clone()],
        }))
        .unwrap(),
    )
    .unwrap();
    ok(&index(&dir, &[]));
    let doc = index_json(&dir);
    // The reader writes absent optional keys as null; the entry is the same
    // entry once those are dropped.
    let got: Vec<serde_json::Value> = doc["plugins"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let mut e = e.clone();
            e.as_object_mut().unwrap().retain(|_, v| !v.is_null());
            e
        })
        .collect();
    assert_eq!(got, vec![kept], "{doc}");
}
