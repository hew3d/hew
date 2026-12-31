//! `hew-cli catalog check` for plugins (docs/design/plugins/impl/
//! INDEX-PLAN.md I19 and I20). Written before the implementation. Preview
//! builds only. The checks that need the catalog's record
//! (`plugin_id_taken`, `plugin_version_changed`, `plugin_version_order`,
//! `plugin_requires_unlisted`) are specified in `catalog_plugins_build.rs`.
mod common;

use common::{Package, PluginSource, png};
use hew_cli::catalog::{CheckFailure, FetchPolicy, HttpFetcher, check_source, run_check};
use serde_json::{Value, json};
use std::time::Duration;

const ID: &str = "com.example.alpha";

fn policy() -> FetchPolicy {
    FetchPolicy::new(Duration::ZERO, Duration::from_secs(10)).with_loopback()
}

fn check(source: &PluginSource) -> Vec<CheckFailure> {
    let p = policy();
    check_source(&source.reference(), &HttpFetcher::new(&p, None), &p)
}

/// The exit code and standard output of `catalog check`.
fn printed(source: &PluginSource) -> (i32, String) {
    let p = policy();
    let mut out = Vec::new();
    let code = run_check(
        &[source.reference()],
        &HttpFetcher::new(&p, None),
        &p,
        &mut out,
    );
    (code, String::from_utf8(out).unwrap())
}

fn serving(packages: &[Package]) -> PluginSource {
    let source = PluginSource::web();
    source.publish(packages);
    source
}

fn assert_code(code: &str, package: Package) {
    let failures = check(&serving(&[package]));
    assert_eq!(
        failures.iter().map(|f| f.code).collect::<Vec<_>>(),
        [code],
        "{failures:?}"
    );
    assert!(failures[0].message.contains(ID), "{failures:?}");
}

fn with(extra: Value) -> Package {
    Package::with(ID, "1.0.0", extra)
}

// ------------------------------------------- the printout (I20)

#[test]
fn a_good_source_passes_and_prints_each_plugins_authority() {
    let a = with(json!({
        "permissions": ["model.read", "model.write"],
        "optionalPermissions": ["clipboard"],
        "activation": ["on_startup"],
        "activationReason": "Watches the model.",
        "contributes": {
            "commands": [ { "id": "reshape", "class": "mutating", "summary": "Reshapes." } ],
            "windows": [ { "id": "main", "title": "Main", "html": "window.html" } ]
        }
    }))
    .icon("alpha.png", png());
    let b = Package::new("com.example.beta", "2.3.4");
    let source = serving(&[a, b]);
    assert_eq!(check(&source), []);
    let (code, out) = printed(&source);
    assert_eq!(code, 0, "{out}");
    let lower = out.to_lowercase();
    for needle in [
        ID,
        "1.0.0",
        "com.example.beta",
        "2.3.4",
        "model.write",
        "clipboard",
        "optional",
        "startup",
        "windows",
        // The authority summary names the commands and why it starts.
        "reshape",
        "watches the model.",
    ] {
        assert!(lower.contains(needle), "no {needle:?} in:\n{out}");
    }
}

/// The maintainer reads this printout before listing, so no declaration may
/// fall off the end of a long line, whatever the manifest puts ahead of it.
#[test]
fn a_long_manifest_prints_every_permission_command_and_requirement() {
    let namespace = |n| format!("attributes.write:com.example.namespace-number-{n:02}");
    let command = |n| format!("read_a_harmless_listing_number_{n:02}");
    let required = |n| format!("com.example.required-library-number-{n:02}");
    let mut permissions: Vec<String> = (0..20).map(namespace).collect();
    permissions.extend(["model.read".to_string(), "model.write".to_string()]);
    let mut commands: Vec<Value> = (0..20)
        .map(|n| json!({ "id": command(n), "class": "read_only", "summary": "Reads." }))
        .collect();
    commands.push(json!({ "id": "wipe_everything", "class": "mutating", "summary": "Wipes." }));
    let requires: Vec<Value> = (0..20)
        .map(|n| json!({ "id": required(n), "range": "^1" }))
        .collect();
    let source = serving(&[with(json!({
        "permissions": permissions,
        "contributes": { "commands": commands },
        "requires": requires,
    }))]);
    let (code, out) = printed(&source);
    assert_eq!(code, 0, "{out}");
    for n in 0..20 {
        for needle in [namespace(n), command(n), required(n)] {
            assert!(out.contains(&needle), "no {needle:?} in:\n{out}");
        }
    }
    for needle in [
        "model.write",
        "wipe_everything (mutating, needs model.write)",
    ] {
        assert!(out.contains(needle), "no {needle:?} in:\n{out}");
    }
    assert!(!out.contains('…'), "{out}");
}

#[test]
fn a_git_source_is_checked_at_the_commit_its_head_resolves_to() {
    let source = PluginSource::git();
    source.publish(&[Package::new(ID, "1.0.0")]);
    assert_eq!(check(&source), []);
    let (code, out) = printed(&source);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains(ID), "{out}");
    let package = source.path(&format!("{ID}-1.0.0.hewplugin"));
    assert!(
        source.requests_for(&package) >= 1,
        "{:?}",
        source.server.requests()
    );
}

#[test]
fn a_failing_plugin_prints_its_code_line_and_exits_one() {
    let source = serving(&[with(json!({ "license": null }))]);
    let (code, out) = printed(&source);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.lines()
            .any(|l| l.starts_with("license_missing: ") && l.contains(ID)),
        "{out}"
    );
}

// ------------------------------------------- I19

#[test]
fn two_entries_with_one_id_are_plugin_duplicate() {
    let failures = check(&serving(&[
        Package::new(ID, "1.0.0"),
        Package::new(ID, "1.1.0"),
    ]));
    assert!(
        failures.iter().any(|f| f.code == "plugin_duplicate"),
        "{failures:?}"
    );
}

#[test]
fn a_wrong_hash_is_plugin_package() {
    let mut p = Package::new(ID, "1.0.0");
    p.entry["sha256"] = "0".repeat(64).into();
    assert_code("plugin_package", p);
}

#[test]
fn bytes_that_are_no_package_are_plugin_invalid() {
    assert_code(
        "plugin_invalid",
        Package::from_bytes(ID, "1.0.0", b"junk".to_vec()),
    );
}

#[test]
fn another_version_inside_is_plugin_entry_mismatch() {
    let mut p = Package::new(ID, "1.0.0");
    p.entry["version"] = "1.0.1".into();
    assert_code("plugin_entry_mismatch", p);
}

#[test]
fn an_org_hew3d_id_is_plugin_reserved_id() {
    let failures = check(&serving(&[Package::new("org.hew3d.mine", "1.0.0")]));
    assert_eq!(
        failures.iter().map(|f| f.code).collect::<Vec<_>>(),
        ["plugin_reserved_id"],
        "{failures:?}"
    );
}

#[test]
fn another_api_is_plugin_api() {
    assert_code("plugin_api", with(json!({ "api": 2 })));
}

#[test]
fn a_network_permission_is_plugin_network() {
    assert_code(
        "plugin_network",
        with(json!({ "permissions": ["network:example.com"] })),
    );
}

#[test]
fn a_bad_icon_is_plugin_icon() {
    assert_code(
        "plugin_icon",
        Package::new(ID, "1.0.0").icon("alpha.png", b"no".to_vec()),
    );
}

#[test]
fn a_license_that_is_no_spdx_id_is_license_format() {
    assert_code("license_format", with(json!({ "license": "mine!" })));
}

#[test]
fn a_package_without_the_cross_origin_header_is_cors() {
    let p = Package::new(ID, "1.0.0");
    let source = serving(std::slice::from_ref(&p));
    source.server.set_cors(&source.path(&p.path), false);
    let failures = check(&source);
    assert!(failures.iter().any(|f| f.code == "cors"), "{failures:?}");
}

// ------------------------------------------- blocked.json and accepted.json

/// `catalog check --catalog <checkout> <ref>` over a checkout holding
/// `files`. The check validates the two files with the build's validator
/// before it fetches the reference, which here names no real source.
fn check_with_files(files: &[(&str, Value)]) -> std::process::Output {
    let checkout = common::checkout(&[], &[], json!([]));
    for (file, value) in files {
        std::fs::write(checkout.join(file), serde_json::to_vec(value).unwrap()).unwrap();
    }
    std::process::Command::new(
        std::env::var_os("CARGO_BIN_EXE_hew-cli").expect("run the tests through cargo"),
    )
    .args(["catalog", "check", "--catalog"])
    .arg(&checkout)
    .arg("github:example/none")
    .output()
    .unwrap()
}

fn assert_file_refused(out: &std::process::Output, file: &str) {
    let t = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.status.code(), Some(1), "{t}");
    assert!(t.contains(file), "no {file} in: {t}");
}

#[test]
fn check_refuses_a_blocked_entry_the_build_refuses() {
    let out = check_with_files(&[(
        "blocked.json",
        json!([{ "id": "not a plugin id", "reason": "Bad." }]),
    )]);
    assert_file_refused(&out, "blocked.json");
}

#[test]
fn check_refuses_a_blocked_json_that_is_not_an_array() {
    let out = check_with_files(&[("blocked.json", json!({}))]);
    assert_file_refused(&out, "blocked.json");
}

#[test]
fn check_refuses_an_accepted_entry_without_a_hash() {
    let out = check_with_files(&[("accepted.json", json!([{ "id": ID, "version": "1.0.0" }]))]);
    assert_file_refused(&out, "accepted.json");
}

#[test]
fn check_refuses_an_accepted_json_that_is_not_an_array() {
    let out = check_with_files(&[("accepted.json", json!({}))]);
    assert_file_refused(&out, "accepted.json");
}

/// A misspelled `version` would otherwise block every version of the id.
#[test]
fn check_refuses_a_blocked_entry_with_an_unknown_key() {
    let out = check_with_files(&[(
        "blocked.json",
        json!([{ "id": ID, "verison": "1.0.0", "reason": "Bad." }]),
    )]);
    assert_file_refused(&out, "blocked.json");
}

#[test]
fn check_refuses_a_blocked_entry_that_is_not_an_object() {
    let out = check_with_files(&[("blocked.json", json!([[ID, null, "Bad.", null]]))]);
    assert_file_refused(&out, "blocked.json");
}

#[test]
fn check_refuses_an_accepted_entry_with_an_unknown_key() {
    let out = check_with_files(&[(
        "accepted.json",
        json!([{ "id": ID, "version": "1.0.0", "sha256": "0".repeat(64), "note": "x" }]),
    )]);
    assert_file_refused(&out, "accepted.json");
}
