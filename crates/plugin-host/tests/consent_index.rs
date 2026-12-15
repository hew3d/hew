//! What the plugin index adds to consent: the "From the Hew plugin list"
//! line in place of the unsigned line, and the Hew version range of a listed
//! version.

#![cfg(hew_preview)]

use plugin_host::{
    ConsentPayload, InstallSource, Installed, UNSIGNED_LINE, consent, consent_summary,
    enable_summary, hew_range_ok, hew_version_ok,
};
use plugin_manifest::Manifest;
use serde_json::json;

const URL: &str = "github:acme/hew-plugins";
const LISTED: &str = "From the Hew plugin list. Published at";

fn manifest(extra: serde_json::Value) -> Manifest {
    let mut m = json!({
        "manifest": 1, "id": "com.example.fixture", "name": "Fixture",
        "version": "2.0.0", "api": 1, "main": "main.js", "permissions": ["model.read"]
    });
    for (k, v) in extra.as_object().unwrap() {
        m[k] = v.clone();
    }
    plugin_manifest::parse(&m.to_string()).expect("a valid manifest")
}

fn index(url: &str) -> InstallSource {
    InstallSource::Index {
        id: "com.example.fixture".into(),
        url: url.into(),
    }
}

fn file() -> InstallSource {
    InstallSource::File {
        name: "fixture.hewplugin".into(),
    }
}

fn installed(source: &InstallSource) -> Installed {
    serde_json::from_value(json!({
        "schema": 1, "id": "com.example.fixture", "version": "1.0.0", "source": source,
        "installed_at_ms": 1, "grant": ["model.read"], "enabled": true, "data_version": 1
    }))
    .unwrap()
}

fn payload(source: &InstallSource) -> ConsentPayload {
    consent(&manifest(json!({})), source, None, None, None)
}

/// Where `needle` starts in `text`, failing with the text when absent.
fn at(text: &str, needle: &str) -> usize {
    text.find(needle)
        .unwrap_or_else(|| panic!("no {needle:?} in:\n{text}"))
}

// --------------------------------------------------------------------- I52

#[test]
fn an_index_install_is_listed_and_not_unsigned() {
    let c = payload(&index(URL));
    assert_eq!(c.listed.as_deref(), Some(URL));
    assert!(!c.unsigned);
    assert_eq!(c.signer, None);
    assert_eq!(c.source, index(URL));
}

#[test]
fn an_update_from_the_index_is_listed_too() {
    let source = index(URL);
    let previous = installed(&file());
    let c = consent(
        &manifest(json!({})),
        &source,
        Some(&previous),
        Some(&manifest(json!({}))),
        None,
    );
    assert_eq!(c.listed.as_deref(), Some(URL));
    assert!(!c.unsigned);
}

#[test]
fn a_file_or_folder_install_is_unsigned_and_not_listed() {
    for source in [
        file(),
        InstallSource::Dir {
            path: "/tmp/x".into(),
        },
    ] {
        let c = payload(&source);
        assert_eq!(c.listed, None);
        assert!(c.unsigned);
        assert!(!consent_summary(&c).contains(LISTED));
    }
}

#[test]
fn a_file_over_an_index_install_is_unsigned_again() {
    let previous = installed(&index(URL));
    let c = consent(
        &manifest(json!({})),
        &file(),
        Some(&previous),
        Some(&manifest(json!({}))),
        None,
    );
    assert_eq!(c.listed, None);
    assert!(c.unsigned);
    let summary = consent_summary(&c);
    assert!(summary.contains(UNSIGNED_LINE));
    assert!(!summary.contains(LISTED));
}

#[test]
fn the_consent_summary_shows_the_list_line_where_the_unsigned_line_goes() {
    let summary = consent_summary(&payload(&index(URL)));
    let id = at(&summary, "ID: com.example.fixture");
    let line = at(&summary, LISTED);
    let url = at(&summary, URL);
    let can = at(&summary, "It can:");
    assert!(id < line && line < url && url < can, "{summary}");
    assert!(!summary.contains(UNSIGNED_LINE), "{summary}");
}

#[test]
fn a_source_reference_cannot_forge_a_line_of_the_confirmation() {
    let hostile = "github:acme/x\nFORGED";
    let c = payload(&index(hostile));
    assert!(c.listed.as_deref().is_some_and(|l| !l.contains('\n')));
    let summary = consent_summary(&c);
    assert!(summary.contains(LISTED), "{summary}");
    assert!(!summary.lines().any(|l| l == "FORGED"), "{summary}");
}

#[test]
fn turning_on_an_index_install_shows_the_list_line_not_the_unsigned_line() {
    let summary = enable_summary(&installed(&index(URL)), &manifest(json!({})));
    let id = at(&summary, "ID: com.example.fixture");
    let line = at(&summary, LISTED);
    let url = at(&summary, URL);
    let can = at(&summary, "It can:");
    assert!(id < line && line < url && url < can, "{summary}");
    assert!(!summary.contains(UNSIGNED_LINE), "{summary}");
}

#[test]
fn turning_on_a_file_install_still_says_unsigned() {
    let summary = enable_summary(&installed(&file()), &manifest(json!({})));
    assert!(summary.contains(UNSIGNED_LINE));
    assert!(!summary.contains(LISTED));
}

// --------------------------------------------------------------------- I28

fn version(s: &str) -> semver::Version {
    semver::Version::parse(s).unwrap()
}

fn range(s: &str) -> semver::VersionReq {
    semver::VersionReq::parse(s).unwrap()
}

/// `(range, running, admitted)`: the pre-release rule of `hew_version_ok`.
const RANGES: &[(&str, &str, bool)] = &[
    (">=1.4, <2", "1.4.0", true),
    (">=1.4, <2", "1.3.9", false),
    (">=1.4, <2", "2.0.0", false),
    ("*", "0.1.0", true),
    (">=1.5.0", "1.5.0-pre.2", true),
    (">=1.5.0", "1.5.0-pre.2+beta.ab12cd34", true),
    ("^1.5", "1.5.0-pre.2", true),
    (">=1.5.1", "1.5.0-pre.2", false),
    ("<1.5.0", "1.5.0-pre.2", false),
    (">=1.5.0-pre.1", "1.5.0-pre.2", true),
    ("=1.5.0-pre.2", "1.5.0-pre.2", true),
    (">=1.5.0-pre.3", "1.5.0-pre.2", false),
    ("^1.5.0-pre.3", "1.5.0-pre.2", false),
    (">1.5.0-pre.2", "1.5.0-pre.2", false),
    (">=1.5.0-pre.3", "1.5.0", true),
    (">=1.4.0-pre.1", "1.5.0-pre.2", true),
    // A derived "now" version (docs/design/dev-version.md section 6).
    (">=1.6.0", "1.6.0-pre.4.dev.1.gf21768dd", true),
    ("^1.6", "1.6.0-pre.4.dev.1.gf21768dd", true),
    (">=1.6.0-pre.3", "1.6.0-pre.4.dev.1.gf21768dd", true),
    (">=1.5, <2", "1.6.0-pre.4.dev.1.gf21768dd", true),
    (">=1.7.0", "1.6.0-pre.4.dev.1.gf21768dd", false),
    (">=1.6.0-pre.5", "1.6.0-pre.4.dev.1.gf21768dd", false),
    (">=1.6.0", "1.6.0-dev.29.gf21768dd", true),
    (">=1.5, <2", "1.6.0-dev.29.gf21768dd", true),
    (">=1.6.0-pre.3", "1.6.0-dev.29.gf21768dd", false),
];

#[test]
fn hew_range_ok_holds_the_pre_release_rule() {
    for &(req, running, admitted) in RANGES {
        assert_eq!(
            hew_range_ok(&range(req), &version(running)),
            admitted,
            "{req} at {running}"
        );
    }
}

#[test]
fn hew_range_ok_agrees_with_hew_version_ok() {
    for &(req, running, _) in RANGES {
        let m = manifest(json!({ "hew": req }));
        assert_eq!(
            hew_range_ok(&range(req), &version(running)),
            hew_version_ok(&m, &version(running)),
            "{req} at {running}"
        );
    }
}
