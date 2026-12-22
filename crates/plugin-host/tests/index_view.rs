//! The view both tiers hand the UI (INDEX-PLAN I12, I40, I44). Written
//! before the implementation. The JSON here is the shape the web wasm
//! export, the shell and the TypeScript UI consume.

#![cfg(hew_preview)]

#[path = "common/index_list.rs"]
mod index_list;

use index_list::*;
use plugin_host::index::{IndexView, InstalledState, OfferKind, SourceKind, ViewState, build_view};
use serde_json::{Value, json};

const READ: &str = "Read the model: every object, component, material, tag, and attribute";
const C: &str = "com.example.gamma";

fn json_of(view: &IndexView) -> Value {
    serde_json::to_value(view).unwrap()
}

#[test]
fn the_view_has_this_shape() {
    let mut alpha = plugin(
        A,
        vec![with(
            with(ver("1.1.0"), "optionalPermissions", json!(["clipboard"])),
            "requires",
            json!([{ "id": B, "range": ">=1.0.0" }]),
        )],
    );
    alpha["homepage"] = json!("https://example.com/alpha");
    alpha["author"] = json!({ "name": "Example Author", "url": "https://example.com" });
    alpha["shop"] = json!(true);
    alpha["icon"] = json!({ "path": "i.png", "commit": COMMIT, "sha256": SHA, "bytes": 5 });
    let l = list(vec![alpha, plugin(B, vec![ver("2.0.0")])], vec![]);

    let view = build_view(Some(&l), &[inst(B, "1.0.0")], &running());
    assert_eq!(
        json_of(&view),
        json!({
            "stale": false,
            "state": "ready",
            "plugins": [
                {
                    "id": A,
                    "name": format!("Name of {A}"),
                    "description": "Does a thing.",
                    "author": { "name": "Example Author", "url": "https://example.com" },
                    "homepage": "https://example.com/alpha",
                    "license": "MIT",
                    "shop": true,
                    "iconSha256": SHA,
                    "version": "1.1.0",
                    "requires": [B],
                    "offer": { "kind": "install", "version": "1.1.0", "needsPlugins": [] },
                    "permissions": [{ "name": "model.read", "text": READ }],
                    "optional": [{
                        "name": "clipboard",
                        "text": "Read and write the clipboard"
                    }],
                    "warnings": []
                },
                {
                    "id": B,
                    "name": format!("Name of {B}"),
                    "description": "Does a thing.",
                    "author": { "name": "Example Author" },
                    "license": "MIT",
                    "shop": false,
                    "version": "2.0.0",
                    "requires": [],
                    "offer": { "kind": "update", "version": "2.0.0", "needsPlugins": [] },
                    "permissions": [{ "name": "model.read", "text": READ }],
                    "optional": [],
                    "warnings": []
                }
            ],
            "installed": [{
                "id": B,
                "offer": { "kind": "update", "version": "2.0.0", "needsPlugins": [] },
                "previousBlocked": false
            }],
            "updates": 1
        })
    );
}

#[test]
fn the_host_fills_in_when_the_list_was_fetched() {
    let mut view = build_view(Some(&list(vec![], vec![])), &[], &running());
    view.fetched_at = Some(1_765_000_000_000);
    view.stale = true;
    let got = json_of(&view);
    assert_eq!(got["fetchedAt"], json!(1_765_000_000_000u64));
    assert_eq!(got["stale"], json!(true));
}

#[test]
fn no_cached_list_and_a_list_that_is_off_are_empty() {
    let empty = |state: &str| json!({ "stale": false, "state": state, "plugins": [], "installed": [], "updates": 0 });
    let none = build_view(None, &[inst(A, "1.0.0")], &running());
    assert_eq!(none.state, ViewState::None);
    assert_eq!(json_of(&none), empty("none"));
    assert_eq!(json_of(&IndexView::off()), empty("off"));
}

#[test]
fn offers_have_these_kind_names() {
    let names: Vec<Value> = [
        OfferKind::Install,
        OfferKind::Update,
        OfferKind::Replace,
        OfferKind::Current,
        OfferKind::NeedsHew,
        OfferKind::NeedsPlugin,
        OfferKind::Blocked,
        OfferKind::Unlisted,
        OfferKind::Unreadable,
    ]
    .iter()
    .map(|k| serde_json::to_value(k).unwrap())
    .collect();
    assert_eq!(
        names,
        [
            "install",
            "update",
            "replace",
            "current",
            "needsHew",
            "needsPlugin",
            "blocked",
            "unlisted",
            "unreadable"
        ]
    );
}

#[test]
fn rows_without_a_plugin_or_an_offer_are_left_out() {
    let l = list(
        vec![
            plugin(A, vec![ver("2.0.0")]),
            delisted(B, vec![ver("2.0.0")]),
            plugin(C, vec![status("1.0.0", "held")]),
        ],
        vec![],
    );
    let folder = InstalledState {
        source: SourceKind::Dir,
        ..inst(A, "1.0.0")
    };
    // A developer folder keeps its listed row, with the Folder offer, and
    // has no installed entry; a delisted plugin that is not installed and
    // a plugin with only held versions have no row.
    let view = build_view(Some(&l), &[folder], &running());
    let rows: Vec<(&str, OfferKind)> = view
        .plugins
        .iter()
        .map(|p| (p.id.as_str(), p.offer.kind))
        .collect();
    assert_eq!(rows, [(A, OfferKind::Folder)]);
    assert!(view.installed.is_empty(), "{:?}", view.installed);
    assert_eq!(view.updates, 0);

    // Installed, the delisted one has a row; one not on the list at all
    // has an installed entry and no plugin entry.
    let other = "com.example.other";
    let view = build_view(
        Some(&l),
        &[inst(B, "1.0.0"), inst(other, "1.0.0")],
        &running(),
    );
    let ids: Vec<&str> = view.plugins.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, [A, B]);
    let installed: Vec<(&str, OfferKind)> = view
        .installed
        .iter()
        .map(|i| (i.id.as_str(), i.offer.kind))
        .collect();
    assert_eq!(
        installed,
        [(B, OfferKind::Unlisted), (other, OfferKind::Unlisted)]
    );
}

#[test]
fn updates_counts_update_and_replace_only() {
    let l = list(
        vec![
            plugin(A, vec![ver("2.0.0")]),
            plugin(B, vec![ver("2.0.0"), ver("1.0.0")]),
            plugin(C, vec![requires("2.0.0", "com.example.other", ">=1")]),
            plugin("com.example.delta", vec![ver("1.0.0")]),
        ],
        vec![block_version(B, "2.0.0")],
    );
    let installed = [
        inst(A, "1.0.0"),
        inst(B, "2.0.0"),
        inst(C, "1.0.0"),
        inst("com.example.delta", "1.0.0"),
    ];
    let view = build_view(Some(&l), &installed, &running());
    let kinds: Vec<OfferKind> = view.installed.iter().map(|i| i.offer.kind).collect();
    assert_eq!(
        kinds,
        [
            OfferKind::Update,
            OfferKind::Replace,
            OfferKind::NeedsPlugin,
            OfferKind::Current
        ]
    );
    assert_eq!(view.updates, 2);
}

#[test]
fn previous_blocked_follows_the_version_a_roll_back_would_bring() {
    let l = list(
        vec![plugin(A, vec![ver("2.0.0")])],
        vec![block_version(A, "1.0.0"), block_id(B)],
    );
    let with_previous = |id, previous: Option<&str>| InstalledState {
        previous_version: previous.map(v),
        ..inst(id, "2.0.0")
    };
    let flag = |state: InstalledState| {
        build_view(Some(&l), &[state], &running()).installed[0].previous_blocked
    };
    assert!(flag(with_previous(A, Some("1.0.0"))));
    assert!(!flag(with_previous(A, Some("1.5.0"))));
    assert!(!flag(with_previous(A, None)));
    assert!(flag(with_previous(B, Some("1.0.0"))));
}

#[test]
fn a_row_describes_the_version_it_is_about() {
    let newer_hew = with(hew("3.0.0", ">=9"), "permissions", json!(["model.write"]));
    let l = list(
        vec![
            plugin(A, vec![newer_hew, hew("2.0.0", ">=8")]),
            plugin(B, vec![status("5.0.0", "gone"), ver("4.0.0")]),
        ],
        vec![],
    );
    let view = build_view(Some(&l), &[inst(B, "4.0.0")], &running());
    // Needs a newer Hew: the highest candidate.
    let a = &view.plugins[0];
    assert_eq!(a.offer.kind, OfferKind::NeedsHew);
    assert_eq!(a.version, "3.0.0");
    assert_eq!(a.permissions[0].name, "model.write");
    assert_eq!(a.offer.needs_hew.as_deref(), Some(">=9"));
    // Current: `highest`.
    let b = &view.plugins[1];
    assert_eq!(b.offer.kind, OfferKind::Current);
    assert_eq!(b.version, "5.0.0");
}

#[test]
fn text_from_the_list_is_cleaned_and_only_https_links_are_kept() {
    let mut alpha = plugin(A, vec![requires("1.0.0", B, ">=1")]);
    alpha["name"] = json!("Cut\u{202E}  List\n");
    alpha["description"] = json!("Two\n\u{200B}lines");
    alpha["author"] = json!({ "name": "An\u{2066}na", "url": "http://example.com" });
    alpha["homepage"] = json!("javascript:alert(1)");
    let mut beta = plugin(B, vec![ver("1.0.0")]);
    beta["name"] = json!("Be\u{202E}ta");
    let block = json!({
        "id": C, "reason": format!("\u{202E}{}", "x".repeat(600)),
        "link": "http://example.com/why"
    });
    let l = list(vec![alpha, beta], vec![block]);
    let view = build_view(Some(&l), &[inst(C, "1.0.0")], &running());

    let a = &view.plugins[0];
    assert_eq!(a.name, "Cut List");
    assert_eq!(a.description, "Two lines");
    assert_eq!(a.author.name, "Anna");
    assert_eq!(a.author.url, None);
    assert_eq!(a.homepage, None);
    assert_eq!(a.offer.needs_plugins[0].name, "Beta");

    let offer = &view.installed[0].offer;
    assert_eq!(offer.kind, OfferKind::Blocked);
    assert_eq!(offer.reason, Some(format!("{}…", "x".repeat(499))));
    assert_eq!(offer.link, None);
}

#[test]
fn installed_state_reads_the_webs_json() {
    let got: Vec<InstalledState> = serde_json::from_value(json!([
        { "id": A, "version": "1.0.0", "source": "index", "blocked": true,
          "previousVersion": "0.9.0" },
        { "id": B, "unreadable": true }
    ]))
    .unwrap();
    assert_eq!(
        got,
        [
            InstalledState {
                blocked: true,
                previous_version: Some(v("0.9.0")),
                ..inst(A, "1.0.0")
            },
            InstalledState {
                source: SourceKind::File,
                ..unreadable(B)
            },
        ]
    );
}

#[test]
fn a_listed_version_with_a_window_carries_window_can_send() {
    let l = list(
        vec![
            plugin(A, vec![with(ver("1.0.0"), "windows", json!(true))]),
            plugin(B, vec![ver("1.0.0")]),
        ],
        vec![],
    );
    let view = build_view(Some(&l), &[], &running());
    let warnings = |id: &str| {
        view.plugins
            .iter()
            .find(|p| p.id == id)
            .unwrap()
            .warnings
            .clone()
    };
    assert_eq!(warnings(A), ["window_can_send"]);
    assert!(warnings(B).is_empty());
}
