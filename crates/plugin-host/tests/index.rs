//! The plugin list parser (INDEX-PLAN I11, I14): golden tests over the
//! fixtures in `tests/fixtures/index/`. Written before the parser; every
//! test that calls `parse_list` fails until it is implemented.

use std::path::PathBuf;

use plugin_host::index::{
    BlockedEntry, ListError, ListedPlugin, ListedVersion, PluginList, Status, parse_list,
};
use serde_json::json;

/// The cap on a whole `plugin-list.json` (I11, I14, 2.8): 4 MiB.
const LIST_LIMIT: usize = 4 * 1024 * 1024;

const SHA_LOWER: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const COMMIT_40: &str = "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2";

fn fixture(name: &str) -> Vec<u8> {
    let path: PathBuf =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"))
            .join("tests")
            .join("fixtures")
            .join("index")
            .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn parse_fixture(name: &str) -> PluginList {
    parse_list(&fixture(name))
        .unwrap_or_else(|e| panic!("{name} should parse, but was refused as {}", e.name()))
}

fn plugin<'a>(list: &'a PluginList, id: &str) -> &'a ListedPlugin {
    list.plugins
        .iter()
        .find(|p| p.id == id)
        .unwrap_or_else(|| panic!("plugin {id} is not in the list"))
}

fn version<'a>(p: &'a ListedPlugin, v: &str) -> &'a ListedVersion {
    p.versions
        .iter()
        .find(|x| x.version == v)
        .unwrap_or_else(|| panic!("version {v} of {} is not in the list", p.id))
}

fn ids(list: &PluginList) -> Vec<&str> {
    list.plugins.iter().map(|p| p.id.as_str()).collect()
}

/// The version strings of a plugin, sorted, so the check does not depend
/// on the order the parser keeps them in.
fn version_strings(p: &ListedPlugin) -> Vec<&str> {
    let mut v: Vec<&str> = p.versions.iter().map(|x| x.version.as_str()).collect();
    v.sort_unstable();
    v
}

// ---- the valid list ------------------------------------------------------

#[test]
fn a_valid_list_keeps_every_field() {
    let list = parse_fixture("list-valid.json");
    assert_eq!(list.hew, 1);
    assert_eq!(list.built, "2026-12-10T09:00:00Z");
    assert_eq!(list.plugins.len(), 2);

    let cut = plugin(&list, "com.example.cutlist");
    assert_eq!(cut.source, "github:example/cutlist");
    assert!(cut.listed);
    assert_eq!(cut.name, "Cut List");
    assert_eq!(cut.description, "Adds a cut list sheet to Shop Mode.");
    assert_eq!(cut.author.name, "Example Author");
    assert_eq!(cut.author.url.as_deref(), Some("https://example.com"));
    assert_eq!(cut.homepage.as_deref(), Some("https://example.com/cutlist"));
    assert_eq!(cut.license, "MIT");
    assert!(cut.shop);
    assert_eq!(cut.highest, "1.2.0");

    let icon = cut.icon.as_ref().expect("the cut list plugin has an icon");
    assert_eq!(icon.path, "icons/cutlist.png");
    assert_eq!(icon.commit.as_deref(), Some(COMMIT_40));
    assert_eq!(icon.sha256, SHA_LOWER);
    assert_eq!(icon.bytes, 2048);

    // Versions keep the order the file gives: newest first.
    let order: Vec<&str> = cut.versions.iter().map(|v| v.version.as_str()).collect();
    assert_eq!(order, ["1.3.0", "1.2.0", "1.0.0"]);
}

#[test]
fn a_held_version_keeps_its_held_for_and_its_status() {
    let list = parse_fixture("list-valid.json");
    let held = version(plugin(&list, "com.example.cutlist"), "1.3.0");
    assert_eq!(held.status, Status::Held);
    assert_eq!(held.held_for.as_deref(), Some("gains model.write"));
    assert_eq!(held.hew_range.as_deref(), Some(">=1.5, <2"));
    assert_eq!(held.commit.as_deref(), Some(COMMIT_40));
    assert_eq!(held.package, "plugins/cutlist-1.3.0.hewplugin");
    assert_eq!(
        held.sha256,
        "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210"
    );
    assert_eq!(held.bytes, 150_000);
    assert_eq!(held.api, 1);
    assert_eq!(held.permissions, ["model.read", "model.write"]);
    assert!(held.optional_permissions.is_empty());
    assert!(held.requires.is_empty());
    assert_eq!(held.seen, "2026-12-09T18:00:00Z");
}

#[test]
fn an_ok_version_keeps_its_permissions_requires_and_authority() {
    let list = parse_fixture("list-valid.json");
    let ok = version(plugin(&list, "com.example.cutlist"), "1.2.0");
    assert_eq!(ok.status, Status::Ok);
    assert_eq!(ok.held_for, None);
    assert_eq!(ok.permissions, ["model.read"]);
    assert_eq!(ok.optional_permissions, ["model.write"]);
    assert!(!ok.startup);
    assert!(!ok.windows);

    assert_eq!(ok.requires.len(), 1);
    assert_eq!(ok.requires[0].id, "com.example.units");
    assert_eq!(ok.requires[0].range, ">=1.0.0");

    let a = &ok.authority;
    assert_eq!(a.permissions, ["model.read"]);
    assert_eq!(a.optional_permissions, ["model.write"]);
    assert!(!a.startup);
    assert!(!a.windows);
    assert_eq!(a.name, "Cut List");
    assert_eq!(
        a.activation_reason.as_deref(),
        Some("The sheet opens from the Shop menu.")
    );
    assert_eq!(a.commands.len(), 1);
    assert_eq!(a.commands[0].id, "cutlist.open");
    assert_eq!(a.commands[0].class, "read_only");
    assert_eq!(a.commands[0].permission, "model.read");
    assert_eq!(a.contributes, ["sheets"]);
}

#[test]
fn a_gone_version_is_kept_with_status_gone() {
    let list = parse_fixture("list-valid.json");
    let gone = version(plugin(&list, "com.example.cutlist"), "1.0.0");
    assert_eq!(gone.status, Status::Gone);
    assert_eq!(gone.hew_range, None, "an absent hewRange means every Hew");
    assert_eq!(gone.seen, "2026-11-01T08:00:00Z");
}

#[test]
fn a_web_source_has_no_commit_and_no_icon_when_none_is_given() {
    let list = parse_fixture("list-valid.json");
    let units = plugin(&list, "com.example.units");
    assert_eq!(units.source, "web:https://example.com/units/hew.json");
    assert!(units.icon.is_none());
    assert!(units.homepage.is_none());
    assert!(units.author.url.is_none());
    assert!(!units.shop);
    assert_eq!(units.license, "LicenseRef-Example-Proprietary");
    assert_eq!(units.highest, "1.0.0");
    let v = version(units, "1.0.0");
    assert_eq!(v.commit, None, "a web source has no commit");
    assert!(v.windows);
}

#[test]
fn a_valid_list_keeps_its_blocked_entries() {
    let list = parse_fixture("list-valid.json");
    assert_eq!(
        list.blocked,
        vec![
            BlockedEntry {
                id: "com.example.malware".into(),
                version: None,
                reason: "Reads files it should not.".into(),
                link: Some("https://example.com/advisory".into()),
            },
            BlockedEntry {
                id: "com.example.cutlist".into(),
                version: Some("1.0.0".into()),
                reason: "Crashes on save.".into(),
                link: None,
            },
        ]
    );
}

// ---- whole-list refusals: plugin_list_invalid ----------------------------

#[test]
fn a_list_that_is_not_usable_is_refused_as_plugin_list_invalid() {
    for name in [
        "list-not-json.json",
        "list-not-object.json",
        "list-no-plugins.json",
        "list-plugins-not-array.json",
        "list-hew-missing.json",
        "list-hew-0.json",
        "list-hew-2.json",
        "list-hew-string.json",
    ] {
        let err = parse_list(&fixture(name))
            .expect_err(&format!("{name} should be refused, but it parsed"));
        assert_eq!(err, ListError::Invalid, "{name}");
        assert_eq!(err.name(), "plugin_list_invalid", "{name}");
    }
}

#[test]
fn a_list_over_4_mib_is_refused_and_one_of_exactly_4_mib_is_read() {
    let mut doc: serde_json::Value = serde_json::from_slice(&fixture("list-valid.json")).unwrap();
    doc["plugins"][0]["description"] = json!("");
    let base = serde_json::to_vec(&doc).unwrap().len();
    let pad = LIST_LIMIT - base;

    doc["plugins"][0]["description"] = json!("x".repeat(pad));
    let at_limit = serde_json::to_vec(&doc).unwrap();
    assert_eq!(at_limit.len(), LIST_LIMIT);
    assert!(
        parse_list(&at_limit).is_ok(),
        "a list of exactly 4 MiB is within the cap (2.8)"
    );

    doc["plugins"][0]["description"] = json!("x".repeat(pad + 1));
    let over = serde_json::to_vec(&doc).unwrap();
    assert_eq!(over.len(), LIST_LIMIT + 1);
    assert_eq!(
        parse_list(&over).unwrap_err(),
        ListError::Invalid,
        "a list over 4 MiB is refused as plugin_list_invalid (2.8)"
    );
}

// ---- entries dropped one at a time (I14) --------------------------------

#[test]
fn a_plugin_that_fails_the_id_or_icon_rule_is_dropped_and_the_rest_kept() {
    let list = parse_fixture("plugins-dropped.json");
    assert_eq!(
        ids(&list),
        ["com.example.kept-a", "com.example.kept-b"],
        "only the two plugins with valid ids and icons are kept"
    );
}

#[test]
fn a_version_that_fails_a_rule_is_dropped_and_its_plugin_kept() {
    let list = parse_fixture("versions-dropped.json");
    let p = plugin(&list, "com.example.versions");

    let mut expected = vec![
        // Kept: the baseline, the exact 64 MiB, a prerelease, the 64-hex
        // commit, the 40-hex commit.
        "1.0.1",
        "1.1.0",
        "1.4.0-pre.1",
        "1.6.0",
        "2.0.0",
    ];
    expected.sort_unstable();
    assert_eq!(
        version_strings(p),
        expected,
        "a version that fails one rule is dropped; a version on a boundary is kept"
    );
}

// ---- blocked entries (I14) -----------------------------------------------

#[test]
fn a_blocked_entry_with_a_valid_id_is_kept_and_anything_else_wrong_blocks_the_id() {
    let list = parse_fixture("blocked-entries.json");
    let got: Vec<(&str, Option<&str>)> = list
        .blocked
        .iter()
        .map(|b| (b.id.as_str(), b.version.as_deref()))
        .collect();
    assert_eq!(
        got,
        [
            ("com.example.whole", None),
            ("com.example.one", Some("1.0.0")),
            // A bad version is not an error: the whole id is blocked.
            ("com.example.badver", None),
            // A bad link is not an error: the whole id is blocked.
            ("com.example.badlink", None),
            // A bad reason is not an error: the whole id is blocked.
            ("com.example.badreason", None),
        ],
        "entries with an invalid id, no id, or not an object are dropped"
    );
    assert_eq!(list.blocked[0].reason, "Whole id.");
    assert_eq!(
        list.blocked[0].link.as_deref(),
        Some("https://example.com/a")
    );
    assert_eq!(list.blocked[1].reason, "One version.");
    assert_eq!(list.blocked[3].link, None);
}

// ---- eleven versions (I11, Q9) ----------------------------------------

/// A list may hold eleven versions of one plugin (ten newest plus the
/// baseline), and both the parser and the view keep the plugin.
#[test]
fn a_plugin_with_eleven_versions_is_read_and_shown() {
    let mut doc: serde_json::Value = serde_json::from_slice(&fixture("list-valid.json")).unwrap();
    let template = doc["plugins"][0]["versions"][0].clone();
    let versions: Vec<serde_json::Value> = (0..11)
        .map(|m| {
            let mut v = template.clone();
            v["version"] = json!(format!("1.6.{m}"));
            v["package"] = json!(format!("p-1.6.{m}.hewplugin"));
            v
        })
        .collect();
    doc["plugins"][0]["versions"] = json!(versions);
    doc["plugins"][0]["highest"] = json!("1.6.10");
    let list = parse_list(&serde_json::to_vec(&doc).unwrap())
        .unwrap_or_else(|e| panic!("refused as {}", e.name()));
    let plugin = &list.plugins[0];
    assert_eq!(plugin.versions.len(), 11, "{:?}", version_strings(plugin));
    let view = plugin_host::index::build_view(Some(&list), &[], &semver::Version::new(1, 6, 0));
    let row = view
        .plugins
        .iter()
        .find(|p| p.id == plugin.id)
        .unwrap_or_else(|| panic!("the view drops the plugin: {view:?}"));
    assert_eq!(row.version, "1.6.10", "{view:?}");
}
