//! Catalog keys in manifest text (M5 D34 to D36). A `{ "$t": key }` is
//! accepted wherever a `LocalizableString` is: the manifest's `name`,
//! `description` and `activationReason`, and every label and title under
//! `contributes`. Its length is checked after it is resolved, by the host,
//! so `check_text` lets a key pass. `LocalizationKeyUnsupported` and its
//! wire name `localization_key_unsupported` are gone.
//!
//! The shared table (`tests/locale_cases.json`) is also read by the
//! consent sheet's and the registry's resolvers (their crates' own
//! `tests/locale_cases.rs`) and by `app/src/plugins/localeCases.test.ts`.

use plugin_manifest::{LocalizableString, Manifest, ManifestError};
use serde_json::{Value, json};

const CASES: &str = include_str!("locale_cases.json");
const LIB_SOURCE: &str = include_str!("../src/lib.rs");
const CONTRIBUTIONS_SOURCE: &str = include_str!("../src/contributions.rs");

fn cases() -> Vec<Value> {
    let table: Value = serde_json::from_str(CASES).unwrap();
    let cases = table["cases"].as_array().unwrap().clone();
    assert!(cases.len() >= 12, "the table lost its cases");
    cases
}

/// A manifest with `extra` laid over a minimal one.
fn parse(extra: Value) -> Result<Manifest, ManifestError> {
    let mut m = json!({
        "manifest": 1, "id": "com.example.keys", "name": "Keys",
        "version": "1.0.0", "api": 1, "main": "main.js"
    });
    for (k, v) in extra.as_object().unwrap() {
        m[k] = v.clone();
    }
    plugin_manifest::parse(&m.to_string())
}

fn contributes(c: Value) -> Result<Manifest, ManifestError> {
    parse(json!({ "contributes": c }))
}

fn key(k: &str) -> Value {
    json!({ "$t": k })
}

const COMMAND: &str = r#"[{"id": "run", "class": "read_only", "summary": "Runs."}]"#;

fn commands() -> Value {
    serde_json::from_str(COMMAND).unwrap()
}

#[test]
fn text_for_answers_plain_and_by_locale_cases_of_the_shared_table() {
    let mut checked = 0;
    for case in cases() {
        let text = &case["text"];
        if text.get("$t").is_some() {
            continue;
        }
        let parsed: LocalizableString = serde_json::from_value(text.clone()).unwrap();
        // The chain is ["en", default]: the exact tag `en` first.
        assert_eq!(
            parsed.text_for("en"),
            case["expected"].as_str().unwrap(),
            "{}",
            case["name"]
        );
        checked += 1;
    }
    assert!(checked >= 4);
}

#[test]
fn text_for_still_answers_the_key_itself_for_a_key() {
    // The manifest crate holds no catalog: a key resolves to itself here and
    // the host resolves it against the catalogs.
    let parsed: LocalizableString = serde_json::from_value(key("name")).unwrap();
    assert_eq!(parsed.text_for("de"), "name");
    assert_eq!(parsed, LocalizableString::Key { key: "name".into() });
}

#[test]
fn a_key_is_accepted_for_the_name_the_description_and_the_activation_reason() {
    for (field, extra) in [
        ("name", json!({ "name": key("name") })),
        ("description", json!({ "description": key("description") })),
        (
            "activationReason",
            json!({ "activation": ["on_startup"], "activationReason": key("why") }),
        ),
    ] {
        let manifest = parse(extra).unwrap_or_else(|e| panic!("{field}: {e:?}"));
        match field {
            "name" => assert_eq!(manifest.name, LocalizableString::Key { key: "name".into() }),
            "description" => assert!(matches!(
                manifest.description,
                Some(LocalizableString::Key { .. })
            )),
            _ => assert!(matches!(
                manifest.activation_reason,
                Some(LocalizableString::Key { .. })
            )),
        }
    }
}

#[test]
fn a_key_is_accepted_in_every_label_and_title_under_contributes() {
    let sites: Vec<(&str, Value)> = vec![
        (
            "command label",
            json!({ "commands": [{"id": "run", "class": "read_only", "summary": "Runs.", "label": key("command.run")}] }),
        ),
        (
            "action label",
            json!({ "commands": commands(), "actions": [{"id": "run", "label": key("action.run"), "command": "run"}] }),
        ),
        (
            "action description",
            json!({ "commands": commands(), "actions": [{"id": "run", "label": "Run", "command": "run", "description": key("action.run.description")}] }),
        ),
        (
            "toolbar label",
            json!({ "commands": commands(),
                    "actions": [{"id": "run", "label": "Run", "command": "run"}],
                    "toolbars": [{"id": "main", "label": key("toolbar.main"), "items": ["run"]}] }),
        ),
        (
            "submenu label",
            json!({ "commands": commands(),
                    "actions": [{"id": "run", "label": "Run", "command": "run"}],
                    "menus": { "tools": [{"submenu": key("menu.more"), "items": ["run"]}] } }),
        ),
        (
            "export format label",
            json!({ "commands": commands(),
                    "exportFormats": [{"id": "csv", "label": key("format.csv"), "extension": "csv"}] }),
        ),
        (
            "window title",
            json!({ "commands": commands(),
                    "windows": [{"id": "main", "title": key("window.main"), "html": "ui/index.html"}] }),
        ),
    ];
    for (site, c) in sites {
        if let Err(e) = contributes(c) {
            panic!("{site}: a key is refused: {e:?} ({})", e.name());
        }
    }
}

#[test]
fn a_key_longer_than_any_text_limit_still_passes_the_manifest() {
    // The text's length is checked after resolution, by the host. The key
    // is bounded by the catalog rules (1 to 128 characters), not by the
    // 64-character label limit.
    let long = "k".repeat(100);
    let manifest = contributes(json!({
        "commands": commands(),
        "actions": [{"id": "run", "label": key(&long), "command": "run"}]
    }))
    .unwrap();
    let action = &manifest.contributes.actions[0];
    assert_eq!(action.label, LocalizableString::Key { key: long });
}

#[test]
fn plain_and_by_locale_text_is_still_length_checked() {
    let too_long = "x".repeat(65);
    for label in [
        json!(too_long),
        json!({ "en": "ok", "de": too_long }),
        json!(""),
    ] {
        let err = contributes(json!({
            "commands": commands(),
            "actions": [{"id": "run", "label": label, "command": "run"}]
        }))
        .unwrap_err();
        assert_eq!(err.name(), "text_too_long", "{label}");
    }
}

#[test]
fn a_key_round_trips_through_serialization() {
    let manifest = contributes(json!({
        "commands": commands(),
        "actions": [{"id": "run", "label": key("action.run"), "command": "run"}]
    }))
    .unwrap();
    let text = serde_json::to_value(&manifest).unwrap();
    assert_eq!(
        text["contributes"]["actions"][0]["label"],
        json!({ "$t": "action.run" })
    );
}

#[test]
fn the_unsupported_key_refusal_is_gone() {
    for (file, source) in [
        ("lib.rs", LIB_SOURCE),
        ("contributions.rs", CONTRIBUTIONS_SOURCE),
    ] {
        for gone in [
            "LocalizationKeyUnsupported",
            "localization_key_unsupported",
            "check_no_key",
        ] {
            assert!(!source.contains(gone), "{file} still names {gone}");
        }
    }
}
