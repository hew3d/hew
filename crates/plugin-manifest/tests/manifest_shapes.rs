//! Manifest shape fixtures for checkpoint B (M21).
//!
//! The oracle is `docs/design/plugins/impl/CB-MANIFEST-SHAPES.md`, section 5:
//! the fixtures live under `tests/golden/valid/` and `tests/golden/invalid/`,
//! and each invalid one has a sibling `<name>.error` holding the refusal name
//! the parser must return. This test walks the named fixtures and checks
//! each valid one parses and each invalid one fails with exactly its named
//! error. Names come from `ManifestError::name()`, as the document requires
//! (section 4: "Names follow the crate's").
//!
//! This file is written first. It compiles against the current crate (it
//! uses only `parse`, `name` and `MAX_ACTIONS`), but it FAILS until M0 adds
//! the new refusal names and the `MAX_ACTIONS` constant in `src/`. Do not
//! weaken it to get green; the fixtures are fixed.

use std::path::{Path, PathBuf};

/// Valid fixtures, section 5 "Valid" (5 files).
const VALID: &[&str] = &[
    "contributions",
    "contributions-empty",
    "contributions-absent-commands",
    "contributions-limits",
    "opencutlist",
];

/// Invalid fixtures, section 5 "Invalid" (79 listed) plus the one generated
/// by recipe, `too-many-actions` (80 files in all).
const INVALID: &[&str] = &[
    "action-shortcut",
    "action-missing-label",
    "action-args-array",
    "action-icon-missing-dark",
    "actions-null",
    "toolbar-item-object",
    "menu-nested-submenu",
    "menu-submenu-extra-key",
    "menus-array",
    "window-popout",
    "window-missing-html",
    "window-size-three-numbers",
    "window-size-string",
    "export-format-extensions",
    "import-format-extension",
    "command-label-key",
    "action-id-uppercase",
    "action-id-dotted",
    "action-id-too-long",
    "action-duplicate",
    "action-label-empty",
    "action-label-too-long",
    "action-label-locale-too-long",
    "action-label-key",
    "action-description-too-long",
    "action-description-key",
    "action-icon-dotdot",
    "action-icon-png",
    "action-icon-dark-png",
    "action-command-undeclared",
    "action-command-full-name",
    "action-open-undeclared-window",
    "action-unknown-verb",
    "action-verb-bad-target",
    "action-when-ordering",
    "action-when-empty",
    "toolbar-id-space",
    "toolbar-duplicate",
    "toolbar-label-key",
    "toolbar-item-undeclared",
    "toolbar-separator",
    "toolbar-tool-bad-id",
    "toolbar-too-many-items",
    "menu-root-unknown",
    "menu-root-case",
    "menu-item-undeclared",
    "menu-submenu-item-undeclared",
    "menu-submenu-label-empty",
    "menu-separator-first",
    "menu-separator-last",
    "menu-separator-double",
    "menu-separator-in-submenu",
    "window-id-underscore",
    "window-duplicate",
    "window-title-key",
    "window-title-too-long",
    "window-html-absolute",
    "window-min-too-small",
    "window-default-too-large",
    "window-default-below-min",
    "export-format-duplicate",
    "export-extension-dot",
    "export-extension-uppercase",
    "export-extension-compound",
    "export-extension-executable",
    "export-command-undeclared",
    "export-label-key",
    "import-extensions-empty",
    "import-extensions-nine",
    "import-extension-repeated",
    "import-extension-executable",
    "import-extension-dylib",
    "order-requires-before-contributions",
    "order-ids-before-labels",
    "order-actions-before-menus",
    "order-roots-before-items",
    "order-windows-before-formats",
    "order-export-before-import",
    "order-extension-grammar-before-executable",
    "too-many-actions",
];

/// The one invalid fixture the document generates rather than lists.
const GENERATED: &str = "too-many-actions";

const EXPECTED_VALID_COUNT: usize = 5;
const EXPECTED_LISTED_INVALID_COUNT: usize = 79;
const EXPECTED_GENERATED_COUNT: usize = 1;

fn golden(dir: &str, file: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(dir)
        .join(file)
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

#[test]
fn fixture_counts_match_the_document() {
    assert_eq!(VALID.len(), EXPECTED_VALID_COUNT, "valid fixture count");
    assert_eq!(
        INVALID.len(),
        EXPECTED_LISTED_INVALID_COUNT + EXPECTED_GENERATED_COUNT,
        "invalid fixture count"
    );
    assert!(INVALID.contains(&GENERATED), "generated fixture is listed");
    for name in VALID {
        assert!(
            golden("valid", &format!("{name}.json")).is_file(),
            "missing valid/{name}.json"
        );
    }
    for name in INVALID {
        assert!(
            golden("invalid", &format!("{name}.json")).is_file(),
            "missing invalid/{name}.json"
        );
        assert!(
            golden("invalid", &format!("{name}.error")).is_file(),
            "missing invalid/{name}.error"
        );
    }
}

#[test]
fn valid_shape_fixtures_parse() {
    let mut failures = Vec::new();
    for name in VALID {
        let path = golden("valid", &format!("{name}.json"));
        if let Err(e) = plugin_manifest::parse(&read(&path)) {
            failures.push(format!(
                "{} should parse: {} ({e:?})",
                path.display(),
                e.name()
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn invalid_shape_fixtures_fail_with_their_named_error() {
    let mut failures = Vec::new();
    for name in INVALID {
        let path = golden("invalid", &format!("{name}.json"));
        let want = read(&golden("invalid", &format!("{name}.error")));
        match plugin_manifest::parse(&read(&path)) {
            Ok(_) => failures.push(format!("{} should not parse", path.display())),
            Err(e) if e.name() == want.trim() => {}
            Err(e) => failures.push(format!(
                "{}: want {}, got {} ({e:?})",
                path.display(),
                want.trim(),
                e.name()
            )),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// `too-many-actions.json` holds `MAX_ACTIONS + 1` otherwise valid actions,
/// so it tests the limit and not some other defect; one fewer parses.
#[test]
fn too_many_actions_fixture_is_one_over_the_limit() {
    let text = read(&golden("invalid", &format!("{GENERATED}.json")));
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    let actions = value["contributes"]["actions"].as_array().unwrap();
    assert_eq!(actions.len(), plugin_manifest::MAX_ACTIONS + 1);
    let mut trimmed = value.clone();
    trimmed["contributes"]["actions"]
        .as_array_mut()
        .unwrap()
        .pop();
    plugin_manifest::parse(&trimmed.to_string()).expect("one fewer action parses");
}
