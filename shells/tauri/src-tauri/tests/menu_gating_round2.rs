//! Round 2 of the native-menu gating checks (review D18): Edit > Select All
//! is built through `edit_item`, the builder that keeps the item's key
//! equivalent ungated on macOS so the key reaches a focused text field.
//!
//! The helpers below mirror those in `menu_gating.rs`, which is not changed.

use std::collections::{BTreeMap, BTreeSet};

const MAIN_RS: &str = include_str!("../src/main.rs");

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Built {
    Plain,
    Gated,
    Check,
    Edit,
}

/// `main.rs` without its line comments, and with the one item id that is a
/// constant (`follow::MENU_ID`) written out.
fn code() -> String {
    MAIN_RS
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
        .replace("follow::MENU_ID,", "\"help-sent-reports\",")
}

/// The first string literal among the arguments of a call whose opening
/// parenthesis ends just before `rest`.
fn first_literal(rest: &str) -> Option<&str> {
    let mut depth = 1usize;
    for (at, c) in rest.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return None;
                }
            }
            '"' => {
                let tail = &rest[at + 1..];
                return tail.find('"').map(|end| &tail[..end]);
            }
            _ => {}
        }
    }
    None
}

/// Every item the shell builds under a literal id, with the builders used.
fn built_items(source: &str) -> BTreeMap<String, BTreeSet<Built>> {
    let mut items: BTreeMap<String, BTreeSet<Built>> = BTreeMap::new();
    for (needle, how) in [
        ("MenuItemBuilder::with_id(", Built::Plain),
        ("gated_item(", Built::Gated),
        ("check_item(", Built::Check),
        ("edit_item(", Built::Edit),
    ] {
        for (at, _) in source.match_indices(needle) {
            if source[..at].ends_with("fn ") {
                continue;
            }
            let rest = &source[at + needle.len()..];
            // `with_id(id, ..)` inside a builder helper names no item.
            if how == Built::Plain {
                let arg = rest.trim_start();
                if !(arg.starts_with('"') || arg.starts_with("format!(")) {
                    continue;
                }
            }
            if let Some(id) = first_literal(rest) {
                items.entry(id.to_string()).or_default().insert(how);
            }
        }
    }
    items
}

#[test]
fn select_all_is_built_through_edit_item() {
    let edit: BTreeSet<String> = built_items(&code())
        .into_iter()
        .filter(|(_, how)| how.contains(&Built::Edit))
        .map(|(id, _)| id)
        .collect();
    assert!(
        edit.contains("edit-select-all"),
        "edit-select-all must be built through edit_item so it keeps its \
         macOS key equivalent ungated; edit_item items are {edit:?}"
    );
}
