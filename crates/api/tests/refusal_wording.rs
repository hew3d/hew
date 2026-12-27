//! Wording test for refusal explanations a script receives (design
//! api-review-batch1, D9 and D10).
//!
//! The API may give a different sentence from the app's for a refusal whose
//! UI copy names a mouse or screen action: a script has no cursor and no
//! highlighted face. This test walks every key of the generated UI copy
//! table, asks for the explanation the way a script gets it
//! (`reference_explanation_for`), and fails on any sentence that names a
//! pointer or screen action, in any case or inflection.
//!
//! "Pick" and "Select" are allowed. Inline API-minted explanations and kernel
//! `Display` fallbacks are outside this test.
//!
//! Every offending code is collected before the test fails, so one run lists
//! all of them. Run it with `cargo test -p api --test refusal_wording`.

use api::refusal::{reference_explanation_for, snake_case};

/// The generated table, read as text so the test walks every key without a
/// second hand-kept list. Keys are the lines `"Code" => ...` (or `"Code" =>`
/// with the sentence on the next line).
const GENERATED_TABLE: &str = include_str!("../src/refusal_copy.gen.rs");

/// Stems of the words a script's sentence may not contain. Matched as
/// lowercase substrings, so every inflection is caught: clicked, clicks,
/// Dragging, hovered, cursors, highlighted, Escape, escaped.
const FORBIDDEN_STEMS: &[&str] = &["click", "drag", "hover", "cursor", "highlight", "escape"];

/// Every key of the generated table, in file order, without duplicates.
fn table_keys() -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for line in GENERATED_TABLE.lines() {
        let trimmed = line.trim_start();
        let Some(rest) = trimmed.strip_prefix('"') else {
            continue;
        };
        let Some(end) = rest.find('"') else {
            continue;
        };
        let after = rest[end + 1..].trim_start();
        if !after.starts_with("=>") {
            continue;
        }
        let key = &rest[..end];
        if !keys.iter().any(|k| k == key) {
            keys.push(key.to_string());
        }
    }
    keys
}

/// The forbidden stems a sentence contains, lowercase, in list order.
fn forbidden_in(sentence: &str) -> Vec<&'static str> {
    let lower = sentence.to_ascii_lowercase();
    FORBIDDEN_STEMS
        .iter()
        .copied()
        .filter(|stem| lower.contains(stem))
        .collect()
}

#[test]
fn no_script_facing_refusal_sentence_names_a_pointer_or_screen_action() {
    let keys = table_keys();
    assert!(
        keys.len() > 100,
        "the generated table parsed to only {} keys; the parser is wrong",
        keys.len()
    );

    let mut offenders: Vec<(String, String, Vec<&'static str>)> = Vec::new();
    for key in &keys {
        // The script path takes the snake_case registry name and maps it back
        // to the table's PascalCase key (`pascal_case` in `api::refusal`).
        let name = snake_case(key);
        let sentence = reference_explanation_for(&name).unwrap_or_else(|| {
            panic!(
                "{key}: reference_explanation_for({name:?}) returned None; the table has this key"
            )
        });
        let hits = forbidden_in(&sentence);
        if !hits.is_empty() {
            offenders.push((key.clone(), sentence, hits));
        }
    }

    if !offenders.is_empty() {
        let mut report = format!(
            "{} of {} refusal codes name a pointer or screen action in the explanation a script receives:\n",
            offenders.len(),
            keys.len()
        );
        for (code, sentence, hits) in &offenders {
            report.push_str(&format!(
                "  {code}  [{}]\n      {sentence}\n",
                hits.join(", ")
            ));
        }
        eprintln!("{report}");
        panic!("{report}");
    }
}
