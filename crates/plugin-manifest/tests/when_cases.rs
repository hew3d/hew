//! The shared `when` cases (`tests/golden/when-cases.json`), as far as this
//! crate answers them: it parses and never evaluates, so each `parse` case
//! is accepted or refused as `when_invalid`, and each `eval` expression is
//! accepted. The file's `_about` key describes its layout. The app's tests
//! (`app/src/plugins/when.test.ts`) read the same file.

use proptest::prelude::*;
use serde_json::{Value, json};

const CASES: &str = include_str!("golden/when-cases.json");

/// What a manifest with one action gated on `clause` is refused as.
fn refusal(clause: &str) -> Option<&'static str> {
    let manifest = json!({
        "manifest": 1, "id": "com.example.when", "name": "When", "version": "1.0.0",
        "api": 1, "main": "main.js",
        "contributes": {
            "commands": [{"id": "run", "class": "read_only", "summary": "Runs."}],
            "actions": [{"id": "run", "label": "Run", "command": "run", "when": clause}]
        }
    });
    plugin_manifest::parse(&manifest.to_string())
        .err()
        .map(|error| error.name())
}

fn section(name: &str) -> Vec<Value> {
    let cases: Value = serde_json::from_str(CASES).unwrap();
    let section = cases[name].as_array().unwrap().clone();
    assert!(!section.is_empty(), "{name}");
    section
}

#[test]
fn parse_cases() {
    let mut wrong = Vec::new();
    for case in section("parse") {
        let expr = case["expr"].as_str().unwrap();
        let want = (!case["ok"].as_bool().unwrap()).then_some("when_invalid");
        let got = refusal(expr);
        if got != want {
            wrong.push(format!("{expr:?}: want {want:?}, got {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn every_eval_expression_parses() {
    for case in section("eval") {
        let expr = case["expr"].as_str().unwrap();
        assert_eq!(refusal(expr), None, "{expr:?}");
    }
}

/// Pieces of the language and near misses, to reach past the first token.
const PIECES: &[&str] = &[
    "||",
    "&&",
    "==",
    "!=",
    "!",
    "=",
    "(",
    ")",
    "[",
    "]",
    ",",
    " ",
    "\t",
    "\n",
    "in",
    "true",
    "false",
    "selection.count",
    "selection.kind",
    "selection.kinds",
    "context.depth",
    "tool.active",
    "document.saved",
    "platform",
    "nope",
    ".",
    "-",
    "0",
    "1234567890",
    "'",
    "\"",
    "\\",
    "'a'",
    "é",
    "\0",
    "\u{1F600}",
];

fn clause() -> impl Strategy<Value = String> {
    prop_oneof![
        any::<String>(),
        proptest::collection::vec(proptest::sample::select(PIECES), 0..200)
            .prop_map(|pieces| pieces.concat()),
        // One piece repeated, to the deepest nesting the cap allows and past.
        (
            proptest::sample::select(PIECES),
            0..600usize,
            any::<String>()
        )
            .prop_map(|(piece, count, tail)| piece.repeat(count) + &tail),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn no_clause_panics_the_check(source in clause()) {
        let got = refusal(&source);
        prop_assert!(matches!(got, None | Some("when_invalid")), "{got:?}");
    }
}
