//! How `sync_menu_state` maps the pushed `checked` / `enabled` maps onto the
//! native entries, with fake entries standing in for the menu items.

use super::{apply_checked, apply_enabled, CheckSwitch, MenuSwitch};
use std::cell::Cell;
use std::collections::HashMap;

#[derive(Default)]
struct Fake {
    enabled: Cell<Option<bool>>,
    checked: Cell<Option<bool>>,
}

impl MenuSwitch for Fake {
    fn switch_enabled(&self, value: bool) {
        self.enabled.set(Some(value));
    }
}

impl CheckSwitch for Fake {
    fn switch_checked(&self, value: bool) {
        self.checked.set(Some(value));
    }
}

fn map<T>(entries: &[(&str, T)]) -> HashMap<String, T>
where
    T: Clone,
{
    entries
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect()
}

fn fakes(ids: &[&str]) -> HashMap<String, Fake> {
    ids.iter()
        .map(|id| (id.to_string(), Fake::default()))
        .collect()
}

#[test]
fn enabled_reaches_plain_items_and_check_items() {
    let checks = fakes(&["view-axes"]);
    let items = fakes(&["edit-group"]);
    let enabled = map(&[("view-axes", false), ("edit-group", true)]);
    apply_enabled(&checks, &items, None::<&Fake>, &enabled);
    assert_eq!(checks["view-axes"].enabled.get(), Some(false));
    assert_eq!(items["edit-group"].enabled.get(), Some(true));
}

#[test]
fn enabled_greys_the_open_recent_submenu_by_its_reserved_id() {
    let (checks, items) = (fakes(&[]), fakes(&[]));
    let recent = Fake::default();
    apply_enabled(
        &checks,
        &items,
        Some(&recent),
        &map(&[("submenu:open-recent", false)]),
    );
    assert_eq!(recent.enabled.get(), Some(false));
}

#[test]
fn enabled_ignores_ids_with_no_entry_and_leaves_unnamed_entries_alone() {
    let checks = fakes(&["view-axes"]);
    let items = fakes(&["edit-group", "edit-copy"]);
    let recent = Fake::default();
    apply_enabled(
        &checks,
        &items,
        Some(&recent),
        &map(&[("edit-group", false), ("nope", false)]),
    );
    assert_eq!(items["edit-group"].enabled.get(), Some(false));
    assert_eq!(items["edit-copy"].enabled.get(), None);
    assert_eq!(checks["view-axes"].enabled.get(), None);
    assert_eq!(recent.enabled.get(), None);
}

#[test]
fn checked_reaches_only_check_items() {
    let checks = fakes(&["view-axes"]);
    apply_checked(&checks, &map(&[("view-axes", true), ("edit-group", true)]));
    assert_eq!(checks["view-axes"].checked.get(), Some(true));
    assert_eq!(checks["view-axes"].enabled.get(), None);
}
