//! The consent sheet's English resolver (`english()` in
//! `crates/plugin-host/src/consent.rs`) over the shared table of M5 D36
//! (`crates/plugin-manifest/tests/locale_cases.json`).
//!
//! The consent sheet runs before the plugin is installed and is
//! English-only chrome, so a `{ "$t": key }` resolves from the package's
//! `en` catalog, then its default catalog, then the fallback. The
//! signature these tests fix, which the implementation makes public (it
//! may be `#[doc(hidden)]`):
//!
//! ```ignore
//! pub fn english(
//!     text: &LocalizableString,
//!     catalogs: &[BTreeMap<String, String>], // the chain ["en", default], in order
//!     fallback: &str,
//! ) -> String
//! ```

#![cfg(hew_preview)]

use plugin_host::consent::english;
use plugin_manifest::LocalizableString;
use serde_json::Value;
use std::collections::BTreeMap;

const CASES: &str = include_str!("../../plugin-manifest/tests/locale_cases.json");

fn catalog(value: Option<&Value>) -> BTreeMap<String, String> {
    value
        .and_then(Value::as_object)
        .map(|o| {
            o.iter()
                .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string()))
                .collect()
        })
        .unwrap_or_default()
}

/// The chain `["en", default]` as catalogs; one catalog when default is `en`.
fn chain(case: &Value) -> Vec<BTreeMap<String, String>> {
    let catalogs = &case["catalogs"];
    let default = case["default"].as_str().unwrap();
    let mut out = vec![catalog(catalogs.get("en"))];
    if default != "en" {
        out.push(catalog(catalogs.get(default)));
    }
    out
}

#[test]
fn the_consent_resolver_answers_every_shared_case() {
    let table: Value = serde_json::from_str(CASES).unwrap();
    let mut wrong = Vec::new();
    for case in table["cases"].as_array().unwrap() {
        let text: LocalizableString = serde_json::from_value(case["text"].clone()).unwrap();
        let got = english(&text, &chain(case), case["fallback"].as_str().unwrap());
        let want = case["expected"].as_str().unwrap();
        if got != want {
            wrong.push(format!("{}: wanted {want:?}, got {got:?}", case["name"]));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_name_that_is_a_missing_key_is_the_plugin_id_through_the_fallback() {
    // `display_name` passes the plugin's id as the fallback for the name.
    let key: LocalizableString = serde_json::from_str(r#"{"$t": "name"}"#).unwrap();
    assert_eq!(
        english(&key, &[BTreeMap::new()], "com.example.fixture"),
        "com.example.fixture"
    );
}
