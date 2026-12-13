//! `authority_of`, `authority_gained` and `shop_of` (INDEX-PLAN I13, I21).
//! Written before the implementation.

#![cfg(hew_preview)]

use std::collections::BTreeMap;

use plugin_host::index::{
    Authority, AuthorityCommand, Reason, authority_gained, authority_of, shop_of,
};
use plugin_manifest::Manifest;
use proptest::prelude::*;
use serde_json::{Value, json};

fn manifest(extra: Value) -> Manifest {
    let mut m = json!({
        "manifest": 1, "id": "com.example.fixture", "name": "Fixture",
        "version": "1.0.0", "api": 1, "main": "main.js", "permissions": ["model.read"]
    });
    for (k, x) in extra.as_object().unwrap() {
        m[k] = x.clone();
    }
    plugin_manifest::parse(&m.to_string()).unwrap_or_else(|e| panic!("{e:?}\n{m}"))
}

fn command(id: &str, class: &str, permission: Option<&str>) -> Value {
    let mut c = json!({ "id": id, "class": class, "summary": "Does it." });
    if let Some(p) = permission {
        c["permission"] = json!(p);
    }
    c
}

fn cmd(id: &str, class: &str, permission: &str) -> AuthorityCommand {
    AuthorityCommand {
        id: id.into(),
        class: class.into(),
        permission: permission.into(),
    }
}

fn strings(x: &[&str]) -> Vec<String> {
    x.iter().map(|s| s.to_string()).collect()
}

fn baseline() -> Authority {
    Authority {
        permissions: strings(&["model.read"]),
        optional_permissions: strings(&["files"]),
        startup: false,
        windows: false,
        name: "Fixture".into(),
        activation_reason: Some("Because.".into()),
        commands: vec![
            cmd("look", "read_only", "model.read"),
            cmd("draw", "mutating", "model.write"),
        ],
        contributes: strings(&["menus"]),
    }
}

// ---- one row per I21 reason ----------------------------------------------

#[test]
fn each_reason_and_its_neighbors() {
    use Reason::*;
    type Change = fn(&mut Authority);
    let rows: &[(&str, Change, &[Reason])] = &[
        ("nothing", |_| {}, &[]),
        // permission_added
        (
            "a new required permission",
            |n| n.permissions.push("clipboard".into()),
            &[PermissionAdded],
        ),
        (
            "optional made required",
            |n| {
                n.permissions.push("files".into());
                n.optional_permissions.clear();
            },
            &[PermissionAdded],
        ),
        (
            "a namespace is part of the name",
            |n| n.permissions.push("network:a.example.com".into()),
            &[PermissionAdded],
        ),
        ("a required permission gone", |n| n.permissions.clear(), &[]),
        // optional_added
        (
            "a new optional permission",
            |n| n.optional_permissions.push("library".into()),
            &[OptionalAdded],
        ),
        (
            "required made optional",
            |n| {
                n.permissions.clear();
                n.optional_permissions.push("model.read".into());
            },
            &[],
        ),
        (
            "an optional permission gone",
            |n| n.optional_permissions.clear(),
            &[],
        ),
        // startup_added
        ("starts with Hew", |n| n.startup = true, &[StartupAdded]),
        // windows_added
        ("shows windows", |n| n.windows = true, &[WindowsAdded]),
        // command_authority_changed, either direction
        (
            "read only made mutating",
            |n| n.commands[0] = cmd("look", "mutating", "model.read"),
            &[CommandAuthorityChanged],
        ),
        (
            "mutating made read only",
            |n| n.commands[1] = cmd("draw", "read_only", "model.write"),
            &[CommandAuthorityChanged],
        ),
        (
            "a command asks for more",
            |n| n.commands[0].permission = "files".into(),
            &[CommandAuthorityChanged],
        ),
        (
            "a command asks for less",
            |n| n.commands[1].permission = "model.read".into(),
            &[CommandAuthorityChanged],
        ),
        // command_added
        (
            "a new read only command",
            |n| n.commands.push(cmd("see", "read_only", "model.read")),
            &[],
        ),
        (
            "a new mutating command",
            |n| n.commands.push(cmd("cut", "mutating", "model.write")),
            &[CommandAdded],
        ),
        (
            "a new command with another permission",
            |n| n.commands.push(cmd("see", "read_only", "files")),
            &[CommandAdded],
        ),
        ("a command gone", |n| n.commands.truncate(1), &[]),
        // contribution_added
        (
            "a new kind",
            |n| n.contributes.push("sheets".into()),
            &[ContributionAdded],
        ),
        ("a kind gone", |n| n.contributes.clear(), &[]),
        // name_changed
        ("another name", |n| n.name = "Other".into(), &[NameChanged]),
        // activation_reason_changed
        (
            "another reason",
            |n| n.activation_reason = Some("Else.".into()),
            &[ActivationReasonChanged],
        ),
        ("the reason gone", |n| n.activation_reason = None, &[]),
    ];
    for (what, change, want) in rows {
        let mut new = baseline();
        change(&mut new);
        assert_eq!(authority_gained(&new, &baseline()), *want, "{what}");
    }
}

#[test]
fn starting_or_showing_windows_no_more_is_no_reason() {
    let old = Authority {
        startup: true,
        windows: true,
        ..baseline()
    };
    assert_eq!(authority_gained(&baseline(), &old), Vec::new());
}

#[test]
fn a_reason_given_for_the_first_time_is_a_change() {
    let old = Authority {
        activation_reason: None,
        ..baseline()
    };
    assert_eq!(
        authority_gained(&baseline(), &old),
        [Reason::ActivationReasonChanged]
    );
}

#[test]
fn every_reason_comes_once_in_the_tables_order() {
    use Reason::*;
    let new = Authority {
        permissions: strings(&["model.read", "clipboard", "library"]),
        optional_permissions: strings(&["files", "view", "documents.save"]),
        startup: true,
        windows: true,
        name: "Other".into(),
        activation_reason: Some("Else.".into()),
        commands: vec![
            cmd("look", "mutating", "model.write"),
            cmd("draw", "read_only", "model.read"),
            cmd("cut", "mutating", "model.write"),
            cmd("rip", "mutating", "model.write"),
        ],
        contributes: strings(&["menus", "sheets", "toolbars"]),
    };
    assert_eq!(
        authority_gained(&new, &baseline()),
        [
            PermissionAdded,
            OptionalAdded,
            StartupAdded,
            WindowsAdded,
            CommandAuthorityChanged,
            CommandAdded,
            ContributionAdded,
            NameChanged,
            ActivationReasonChanged,
        ]
    );
}

#[test]
fn reasons_are_written_in_snake_case() {
    assert_eq!(
        serde_json::to_value([Reason::PermissionAdded, Reason::CommandAuthorityChanged]).unwrap(),
        json!(["permission_added", "command_authority_changed"])
    );
}

// ---- authority_of ---------------------------------------------------------

fn sorted(mut x: Vec<String>) -> Vec<String> {
    x.sort();
    x
}

#[test]
fn authority_of_reads_what_the_rules_compare() {
    let m = manifest(json!({
        "permissions": ["model.read", "model.write"],
        "optionalPermissions": ["files"],
        "activation": ["on_startup"],
        "activationReason": "Because.",
        "contributes": {
            "commands": [
                command("look", "read_only", None),
                command("draw", "mutating", None),
                command("save", "read_only", Some("files")),
            ],
        }
    }));
    let a = authority_of(&m, &[]);
    assert_eq!(
        sorted(a.permissions),
        strings(&["model.read", "model.write"])
    );
    assert_eq!(a.optional_permissions, strings(&["files"]));
    assert!(a.startup);
    assert!(!a.windows);
    assert_eq!(a.name, "Fixture");
    assert_eq!(a.activation_reason.as_deref(), Some("Because."));
    let mut commands = a.commands;
    commands.sort_by(|x, y| x.id.cmp(&y.id));
    assert_eq!(
        commands,
        [
            cmd("draw", "mutating", "model.write"),
            cmd("look", "read_only", "model.read"),
            cmd("save", "read_only", "files"),
        ]
    );
    // Commands are not a contribution kind of their own.
    assert_eq!(a.contributes, Vec::<String>::new());
}

fn everything() -> Manifest {
    manifest(json!({
        "contributes": {
            "commands": [command("go", "read_only", None)],
            "actions": [{ "id": "go", "label": "Go", "command": "go" }],
            "menus": { "tools": ["go"] },
            "toolbars": [{ "id": "bar", "label": "Bar", "items": ["go"] }],
            "windows": [{ "id": "w", "title": "W", "html": "w.html" }],
            "sheets": [{ "id": "s", "title": "S", "rows": "go" }],
            "presave": true,
        }
    }))
}

#[test]
fn authority_of_lists_the_kinds_that_are_not_empty() {
    let a = authority_of(&everything(), &[]);
    assert!(a.windows);
    assert_eq!(
        a.contributes,
        strings(&[
            "actions", "menus", "presave", "sheets", "toolbars", "windows"
        ])
    );
    let none = authority_of(&manifest(json!({ "contributes": { "menus": {} } })), &[]);
    assert_eq!(none.contributes, Vec::<String>::new());
}

#[test]
fn authority_of_takes_the_english_text() {
    let by_locale = manifest(json!({
        "name": { "en": "Cut List", "ja": "Other" },
        "activationReason": { "en": "Because." }
    }));
    let a = authority_of(&by_locale, &[]);
    assert_eq!(a.name, "Cut List");
    assert_eq!(a.activation_reason.as_deref(), Some("Because."));

    let keyed = manifest(json!({
        "locales": { "default": "en", "catalogs": "locales/" },
        "name": { "$t": "name" },
        "activationReason": { "$t": "why" }
    }));
    let catalog = |name: &str| {
        BTreeMap::from([
            ("name".to_string(), name.to_string()),
            ("why".to_string(), "Because.".to_string()),
        ])
    };
    let a = authority_of(&keyed, &[catalog("Cut List")]);
    assert_eq!(a.name, "Cut List");
    assert_eq!(a.activation_reason.as_deref(), Some("Because."));
    // A new text under the same key is a new name.
    let b = authority_of(&keyed, &[catalog("Hew Updater")]);
    assert_eq!(authority_gained(&b, &a), [Reason::NameChanged]);
}

// ---- shop_of (I13) --------------------------------------------------------

#[test]
fn shop_of_is_true_for_sheets_print_pages_and_shop_menus() {
    let go = || command("go", "read_only", None);
    let action = || json!([{ "id": "go", "label": "Go", "command": "go" }]);
    let shop = |contributes: Value| shop_of(&manifest(json!({ "contributes": contributes })));
    assert!(shop(json!({
        "commands": [go()],
        "sheets": [{ "id": "s", "title": "S", "rows": "go" }]
    })));
    assert!(shop(json!({
        "commands": [go()],
        "printPages": [{ "id": "p", "label": "P", "count": "go", "page": "go" }]
    })));
    for root in ["shop.document", "shop.settings"] {
        let menus = json!({ root: ["go"] });
        assert!(
            shop(json!({ "commands": [go()], "actions": action(), "menus": menus })),
            "{root}"
        );
    }
    assert!(!shop(
        json!({ "commands": [go()], "actions": action(), "menus": { "tools": ["go"] } })
    ));
    assert!(!shop(json!({ "commands": [go()] })));
}

// ---- properties -----------------------------------------------------------

fn some_of(pool: &'static [&'static str]) -> impl Strategy<Value = Vec<String>> {
    prop::sample::subsequence(pool.to_vec(), 0..=pool.len()).prop_map(|v| strings(&v))
}

const PERMISSIONS: &[&str] = &["model.read", "model.write", "files", "library", "view"];

fn any_authority() -> impl Strategy<Value = Authority> {
    let command = (
        prop::sample::select(vec!["read_only", "mutating"]),
        prop::sample::select(vec!["model.read", "model.write", "files"]),
    );
    (
        (some_of(PERMISSIONS), some_of(PERMISSIONS)),
        (any::<bool>(), any::<bool>()),
        prop::sample::select(vec!["One", "Two"]),
        prop::option::of(prop::sample::select(vec!["Why", "Else"])),
        prop::collection::btree_map(prop::sample::select(vec!["a", "b", "c"]), command, 0..4),
        some_of(&["menus", "sheets", "windows"]),
    )
        .prop_map(
            |(
                (permissions, optional_permissions),
                (startup, windows),
                name,
                why,
                c,
                contributes,
            )| {
                Authority {
                    permissions,
                    optional_permissions,
                    startup,
                    windows,
                    name: name.into(),
                    activation_reason: why.map(str::to_string),
                    commands: c.into_iter().map(|(id, (k, p))| cmd(id, k, p)).collect(),
                    contributes,
                }
            },
        )
}

/// `a` with the items `keep` is false for taken away. The name stays.
fn shrink(a: &Authority, keep: &[bool]) -> Authority {
    let mut keep = keep.iter().copied().cycle();
    let mut kept = || keep.next().unwrap_or(true);
    let mut out = a.clone();
    out.permissions.retain(|_| kept());
    out.optional_permissions.retain(|_| kept());
    out.commands.retain(|_| kept());
    out.contributes.retain(|_| kept());
    out.startup &= kept();
    out.windows &= kept();
    if !kept() {
        out.activation_reason = None;
    }
    out
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 1024, ..ProptestConfig::default() })]

    #[test]
    fn nothing_is_gained_over_itself(a in any_authority()) {
        prop_assert_eq!(authority_gained(&a, &a), Vec::new());
    }

    #[test]
    fn removing_anything_adds_no_reason(
        new in any_authority(),
        base in any_authority(),
        keep in prop::collection::vec(any::<bool>(), 1..24),
    ) {
        let before = authority_gained(&new, &base);
        let after = authority_gained(&shrink(&new, &keep), &base);
        for reason in after {
            prop_assert!(before.contains(&reason), "{:?} appeared", reason);
        }
    }
}
