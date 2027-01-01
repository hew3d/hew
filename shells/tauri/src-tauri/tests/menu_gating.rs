//! Every first-party native menu item can be greyed while a plugin command
//! holds the document: it is registered where `sync_menu_state` finds it.
//!
//! A source check, because the menu cannot be built in a test: its items
//! need the running Wry app on its main thread. `gated_item` and
//! `check_item` are the two builders that register a handle, so an item is
//! reachable exactly when it is built through one of them.
//!
//! Never greyed, by design: the macOS clipboard items (`edit_item`, which
//! must keep their key equivalents for text fields), the app menu, and the
//! window list. The Open Recent entries are greyed as a whole submenu.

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

/// The text of the function `name`, up to the next top-level closing brace.
fn function<'a>(source: &'a str, name: &str) -> &'a str {
    let start = source
        .find(&format!("fn {name}("))
        .or_else(|| source.find(&format!("fn {name}<")))
        .unwrap_or_else(|| panic!("main.rs has no fn {name}"));
    let end = source[start..]
        .find("\n}\n")
        .unwrap_or_else(|| panic!("fn {name} has no end"));
    &source[start..start + end]
}

fn never_greyed_one_by_one(id: &str) -> bool {
    id == "app-settings"
        || id == "app-about"
        || id == "app-check-updates"
        || id == "recent-clear"
        || id.starts_with("recent:")
        || id.starts_with("win-focus:")
}

#[test]
fn every_dispatched_item_is_seen_by_this_check() {
    let source = code();
    let items = built_items(&source);
    let arms: Vec<&str> = function(&source, "menu_action_for")
        .lines()
        .filter_map(|line| line.trim().strip_prefix('"'))
        .filter_map(|line| line.split_once("\" =>").map(|(id, _)| id))
        .collect();
    assert!(arms.len() > 100, "only {} dispatch arms read", arms.len());
    let unseen: Vec<_> = arms.iter().filter(|id| !items.contains_key(**id)).collect();
    assert!(unseen.is_empty(), "dispatched but never built: {unseen:?}");
}

#[test]
fn every_first_party_item_is_registered_for_sync_menu_state() {
    let items = built_items(&code());
    let unreachable: Vec<&String> = items
        .iter()
        .filter(|(id, how)| how.contains(&Built::Plain) && !never_greyed_one_by_one(id))
        .map(|(id, _)| id)
        .collect();
    assert!(
        unreachable.is_empty(),
        "{} items are built with a bare MenuItemBuilder, so sync_menu_state \
         cannot grey them: {unreachable:?}",
        unreachable.len()
    );
}

#[test]
fn only_the_clipboard_and_select_items_stay_ungated_on_macos() {
    let edit: Vec<String> = built_items(&code())
        .into_iter()
        .filter(|(_, how)| how.contains(&Built::Edit))
        .map(|(id, _)| id)
        .collect();
    assert_eq!(
        edit,
        [
            "edit-copy",
            "edit-cut",
            "edit-paste",
            "edit-paste-in-place",
            "edit-select-all"
        ]
    );
}

#[test]
fn sync_menu_state_greys_registered_items_of_both_kinds() {
    let source = code();
    // The mapping itself is exercised by the unit tests in
    // `src/menu_state_tests.rs`; this pins that the command uses it with
    // both handle maps.
    let body = function(&source, "sync_menu_state");
    assert!(
        body.contains("apply_enabled(")
            && body.contains("&guard.checks")
            && body.contains("&guard.items"),
        "sync_menu_state must apply `enabled` through apply_enabled to both handle maps"
    );
    let apply = function(&source, "apply_enabled");
    for lookup in ["checks.get", "items.get", "switch_enabled"] {
        assert!(apply.contains(lookup), "apply_enabled lost {lookup}");
    }
}

#[test]
fn sync_menu_state_greys_the_open_recent_submenu() {
    let source = code();
    let body = function(&source, "apply_enabled");
    assert!(
        body.contains("\"submenu:open-recent\""),
        "sync_menu_state must apply the `enabled` entry \"submenu:open-recent\" \
         to the Open Recent submenu: a submenu is in neither handle map"
    );
}
