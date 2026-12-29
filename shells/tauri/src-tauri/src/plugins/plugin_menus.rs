//! The plugins' part of the native menu (macOS). A document window's page
//! pushes what its plugins contribute with the `plugin_set_menus` command:
//! a [`MenuSpec`]. [`plan`] turns it into the native entries to create; it
//! touches no Tauri type, so it is tested on every platform. The Tauri
//! calls that apply a [`MenuPlan`] to the menu bar live beside it.
//!
//! What [`plan`] does:
//!
//! - It refuses the whole push when its compact JSON is over
//!   [`MAX_PUSH_BYTES`], when a root is not one of the nine first-party
//!   menus (`file`, `edit`, `object`, `view`, `draw`, `tools`, `camera`,
//!   `window`, `help`; root `x` is submenu `submenu:x`), or when any id is
//!   outside its grammar: an item is `plugin:<plugin id>:<id>` or
//!   `plugin:<plugin id>:tool:<id>`, a toolbar and a plugin menu carry a
//!   plugin id, and a toolbar its own id. `<id>` is
//!   `[a-z0-9][a-z0-9-]{0,63}`.
//! - Every text is cleaned with `plugin_host::consent::clean_text`, capped
//!   at 64 characters, then has each `&` doubled (the native menu reads a
//!   lone one as a mnemonic mark). An item is labeled `Label (Plugin)`,
//!   each half cleaned and capped on its own; a label that cleans to
//!   nothing is the id's last part, a plugin name that does is the plugin
//!   id. Submenu titles and plugin menu titles carry no suffix.
//! - In every list, no separator leads, trails or follows another, and a
//!   submenu left with nothing is dropped.
//! - Contributions to a first-party menu are appended after its own items,
//!   behind one leading separator; a root with nothing to add is absent.
//! - Toolbars become one submenu of `submenu:view`, titled
//!   `toolbars_title`, of check items `plugin-toolbar:<plugin id>:<id>`
//!   labeled `Label (Plugin)`, checked when shown. No toolbars, no submenu.
//! - Each plugin with a non-empty menu of its own gets a top-level menu
//!   `plugin-menu:<plugin id>`, in the order given.
//!
//! The shell keeps each document window's last push ([`PluginMenus`]) and
//! shows the one of the window the menu bar follows: the focused document
//! window, else the one menu events go to (`menu_push_accepted` in
//! `main.rs`, the rule `sync_menu_state` follows too). Focusing a window
//! shows its push, or nothing if it made none (its plugins are off, or its
//! host has not started); closing one drops its push, and with no document
//! window left the menu bar has no plugin items. Window menu entries go
//! ahead of the list of open windows, which is rebuilt by removing entries
//! from the end ([`insert_position`]).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use tauri::menu::{
    CheckMenuItemBuilder, MenuItemBuilder, MenuItemKind, PredefinedMenuItem, Submenu,
};
use tauri::{Manager, Wry};

/// The largest push the shell takes, in bytes of compact JSON. The app
/// keeps its pushes under the same number.
pub const MAX_PUSH_BYTES: usize = 256 * 1024;

/// One node of a pushed menu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum SpecNode {
    Item {
        id: String,
        label: String,
        #[serde(rename = "pluginName")]
        plugin_name: String,
        enabled: bool,
    },
    Separator,
    Submenu {
        label: String,
        items: Vec<SpecNode>,
    },
}

/// One plugin's own top-level menu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpecPluginMenu {
    pub plugin: String,
    pub name: String,
    pub items: Vec<SpecNode>,
}

/// One contributed toolbar, for View ▸ Toolbars.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpecToolbar {
    pub plugin: String,
    pub id: String,
    pub plugin_name: String,
    pub label: String,
    pub shown: bool,
}

/// Everything one window's plugins put in the native menu. The default is
/// nothing, which clears them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MenuSpec {
    pub roots: BTreeMap<String, Vec<SpecNode>>,
    pub plugin_menus: Vec<SpecPluginMenu>,
    pub toolbars: Vec<SpecToolbar>,
    pub toolbars_title: String,
    /// The page left plugins out to fit: the Window menu gets "More plugin
    /// commands…", which opens the command palette.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
}

/// One native entry to create.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Item {
        id: String,
        label: String,
        enabled: bool,
    },
    Check {
        id: String,
        label: String,
        checked: bool,
    },
    Separator,
    Submenu {
        label: String,
        entries: Vec<Entry>,
    },
}

/// What is appended to one first-party menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootPlan {
    /// The first-party submenu's native id.
    pub submenu: &'static str,
    pub entries: Vec<Entry>,
}

/// One top-level menu, inserted before the Window menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopMenu {
    pub id: String,
    pub title: String,
    pub entries: Vec<Entry>,
}

/// What to add to the menu bar, after what an earlier push added is gone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MenuPlan {
    pub roots: Vec<RootPlan>,
    pub menus: Vec<TopMenu>,
}

/// Why a push is refused. Nothing of a refused push is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    TooLarge { bytes: usize },
    UnknownRoot(String),
    BadId(String),
}

/// The first-party menus a push may add to, by root name, in menu-bar
/// order.
const ROOTS: [(&str, &str); 9] = [
    ("file", "submenu:file"),
    ("edit", "submenu:edit"),
    ("object", "submenu:object"),
    ("view", "submenu:view"),
    ("draw", "submenu:draw"),
    ("tools", "submenu:tools"),
    ("camera", "submenu:camera"),
    ("window", "submenu:window"),
    ("help", "submenu:help"),
];

/// The item that stands for the plugins left out (`MenuSpec::more`),
/// built in `main.rs`. It is
/// labeled from the menu labels when placed, and is greyed with Window >
/// Plugins (`sync_menu_state`).
const MORE_ID: &str = "win-more-plugin-commands";

/// The longest text shown, in characters, before its `&` are doubled.
const MAX_TEXT_CHARS: usize = 64;

/// `[a-z0-9][a-z0-9-]{0,63}`.
fn local_id_ok(id: &str) -> bool {
    let bytes = id.as_bytes();
    (1..=64).contains(&bytes.len())
        && bytes[0] != b'-'
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

fn plugin_id_ok(id: &str) -> bool {
    plugin_manifest::validate_plugin_id(id).is_ok()
}

/// The plugin id and the last part of an item id, or `None` when the id is
/// outside the grammar.
fn item_parts(id: &str) -> Option<(&str, &str)> {
    let mut parts = id.strip_prefix("plugin:")?.split(':');
    let plugin = parts.next()?;
    let first = parts.next()?;
    let last = match (parts.next(), parts.next()) {
        (None, _) => first,
        (Some(tool), None) if first == "tool" => tool,
        _ => return None,
    };
    (plugin_id_ok(plugin) && local_id_ok(last)).then_some((plugin, last))
}

/// Plugin text as the menu shows it: cleaned and capped, or `fallback` when
/// nothing is left. Not yet escaped.
fn shown(text: &str, fallback: &str) -> String {
    let clean = plugin_host::consent::clean_text(text, MAX_TEXT_CHARS);
    if clean.is_empty() {
        fallback.to_string()
    } else {
        clean
    }
}

/// Doubles each `&`, which the native menu would read as a mnemonic mark.
fn escaped(text: &str) -> String {
    text.replace('&', "&&")
}

/// `Label (Plugin)`, each half cleaned and capped on its own.
fn suffixed(label: &str, label_fallback: &str, name: &str, plugin: &str) -> String {
    escaped(&format!(
        "{} ({})",
        shown(label, label_fallback),
        shown(name, plugin)
    ))
}

/// Drops the separators that would lead, trail or follow another.
fn tidy(entries: Vec<Entry>) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::with_capacity(entries.len());
    for e in entries {
        if e == Entry::Separator && matches!(out.last(), None | Some(Entry::Separator)) {
            continue;
        }
        out.push(e);
    }
    if out.last() == Some(&Entry::Separator) {
        out.pop();
    }
    out
}

/// A pushed list as native entries; refuses the first id outside the
/// grammar.
fn entries(nodes: &[SpecNode]) -> Result<Vec<Entry>, PlanError> {
    let mut out = Vec::with_capacity(nodes.len());
    for node in nodes {
        match node {
            SpecNode::Item {
                id,
                label,
                plugin_name,
                enabled,
            } => {
                let (plugin, last) = item_parts(id).ok_or_else(|| PlanError::BadId(id.clone()))?;
                out.push(Entry::Item {
                    id: id.clone(),
                    label: suffixed(label, last, plugin_name, plugin),
                    enabled: *enabled,
                });
            }
            SpecNode::Separator => out.push(Entry::Separator),
            SpecNode::Submenu { label, items } => {
                let inner = entries(items)?;
                if !inner.is_empty() {
                    out.push(Entry::Submenu {
                        label: escaped(&plugin_host::consent::clean_text(label, MAX_TEXT_CHARS)),
                        entries: inner,
                    });
                }
            }
        }
    }
    Ok(tidy(out))
}

/// View ▸ Toolbars' check items.
fn toolbar_entries(toolbars: &[SpecToolbar]) -> Result<Vec<Entry>, PlanError> {
    toolbars
        .iter()
        .map(|t| {
            if !plugin_id_ok(&t.plugin) {
                return Err(PlanError::BadId(t.plugin.clone()));
            }
            if !local_id_ok(&t.id) {
                return Err(PlanError::BadId(t.id.clone()));
            }
            Ok(Entry::Check {
                id: format!("plugin-toolbar:{}:{}", t.plugin, t.id),
                label: suffixed(&t.label, &t.id, &t.plugin_name, &t.plugin),
                checked: t.shown,
            })
        })
        .collect()
}

/// Plans a push (see the module doc).
pub fn plan(spec: &MenuSpec) -> Result<MenuPlan, PlanError> {
    let bytes = serde_json::to_vec(spec).map_or(usize::MAX, |v| v.len());
    if bytes > MAX_PUSH_BYTES {
        return Err(PlanError::TooLarge { bytes });
    }
    if let Some(root) = spec
        .roots
        .keys()
        .find(|k| !ROOTS.iter().any(|(name, _)| name == k))
    {
        return Err(PlanError::UnknownRoot(root.clone()));
    }
    let toolbars = toolbar_entries(&spec.toolbars)?;
    let mut roots = Vec::new();
    for (name, submenu) in ROOTS {
        let mut list = Vec::new();
        if name == "view" && !toolbars.is_empty() {
            list.push(Entry::Submenu {
                label: escaped(&shown(&spec.toolbars_title, "Toolbars")),
                entries: toolbars.clone(),
            });
            list.push(Entry::Separator);
        }
        if let Some(nodes) = spec.roots.get(name) {
            list.extend(entries(nodes)?);
        }
        let list = tidy(list);
        let mut appended = Vec::new();
        // First, so that it sits directly after Window > Plugins.
        if name == "window" && spec.more {
            appended.push(Entry::Item {
                id: MORE_ID.to_string(),
                label: String::new(),
                enabled: true,
            });
        }
        if !list.is_empty() {
            appended.push(Entry::Separator);
            appended.extend(list);
        }
        if !appended.is_empty() {
            roots.push(RootPlan {
                submenu,
                entries: appended,
            });
        }
    }
    let mut menus = Vec::new();
    for own in &spec.plugin_menus {
        if !plugin_id_ok(&own.plugin) {
            return Err(PlanError::BadId(own.plugin.clone()));
        }
        let list = entries(&own.items)?;
        if !list.is_empty() {
            menus.push(TopMenu {
                id: format!("plugin-menu:{}", own.plugin),
                title: escaped(&shown(&own.name, &own.plugin)),
                entries: list,
            });
        }
    }
    Ok(MenuPlan { roots, menus })
}

/// Where the next plugin entry goes in a menu of `len` entries whose last
/// `tail` entries another owner removes by counting from the end (the
/// Window menu's list of open windows; zero for every other menu).
pub fn insert_position(len: usize, tail: usize) -> usize {
    len.saturating_sub(tail)
}

/// Whether the window labeled `label` may push menus: a document window
/// only.
pub fn caller_allowed(label: &str) -> bool {
    crate::is_document_window_label(label)
}

// ---------------------------------------------------------------------------
// The menu bar. Everything below runs on the main thread: the command is
// synchronous, and the window events that call in are delivered there.
// ---------------------------------------------------------------------------

/// Each document window's last push, planned, and what the menu bar shows
/// now. One menu bar serves every window: it shows the plan of the window
/// menu events would go to, so a window that never pushed (its plugins
/// switched off, or its host not started yet) shows none, not the plan of
/// the window before it.
#[derive(Default)]
pub struct PluginMenus {
    pushed: HashMap<String, MenuPlan>,
    shown: Shown,
}

/// What [`PluginMenus`] put in the menu bar, to take out again.
#[derive(Default)]
struct Shown {
    plan: MenuPlan,
    /// Each entry added to a first-party menu, with that menu.
    added: Vec<(Submenu<Wry>, MenuItemKind<Wry>)>,
    menus: Vec<Submenu<Wry>>,
}

fn lock(state: &Mutex<PluginMenus>) -> std::sync::MutexGuard<'_, PluginMenus> {
    state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Takes a window's push: kept as that window's, and shown when the window
/// is the one the menu bar follows. A refused push is kept as nothing, so
/// what the window showed before goes too.
#[tauri::command]
pub fn plugin_set_menus(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    spec: MenuSpec,
) -> Result<(), super::plugins::ShellError> {
    let label = window.label();
    if !caller_allowed(label) || app.get_webview_window(label).is_none() {
        return Err(super::plugins::refusal(
            "window_not_allowed",
            "Only a model window has plugin menus.",
        ));
    }
    let planned = plan(&spec);
    let kept = planned.clone().unwrap_or_default();
    if let Some(state) = app.try_state::<Mutex<PluginMenus>>() {
        let mut menus = lock(&state);
        menus.pushed.insert(label.to_string(), kept.clone());
        let (focused, any_document_focused, last_focused) = crate::menu_push_facts(&app, &window);
        if crate::menu_push_accepted(
            label,
            focused,
            any_document_focused,
            last_focused.as_deref(),
        ) {
            show(&app, &mut menus, kept);
        }
    }
    match planned {
        Ok(_) => Ok(()),
        Err(PlanError::TooLarge { bytes }) => Err(super::plugins::refusal(
            "menu_too_large",
            &format!("The plugin menus are {bytes} bytes; the most is {MAX_PUSH_BYTES}."),
        )),
        Err(PlanError::UnknownRoot(root)) => Err(super::plugins::refusal(
            "menu_unknown_root",
            &format!("There is no menu {root:?} to add to."),
        )),
        Err(PlanError::BadId(id)) => Err(super::plugins::refusal(
            "menu_bad_id",
            &format!("{id:?} is not a plugin menu id."),
        )),
    }
}

/// A document window gained focus: the menu bar shows its last push, or
/// nothing when it has made none.
pub fn window_focused(app: &tauri::AppHandle, label: &str) {
    if let Some(state) = app.try_state::<Mutex<PluginMenus>>() {
        let mut menus = lock(&state);
        let plan = menus.pushed.get(label).cloned().unwrap_or_default();
        show(app, &mut menus, plan);
    }
}

/// A window closed: its push is dropped, and the menu bar shows the push of
/// the window menu events now go to; with no document window left, none.
pub fn window_gone(app: &tauri::AppHandle, label: &str) {
    if let Some(state) = app.try_state::<Mutex<PluginMenus>>() {
        let mut menus = lock(&state);
        menus.pushed.remove(label);
        let plan = crate::active_document_window(app)
            .and_then(|w| menus.pushed.get(w.label()).cloned())
            .unwrap_or_default();
        show(app, &mut menus, plan);
    }
}

/// Makes the menu bar show `plan` in place of what an earlier push added.
fn show(app: &tauri::AppHandle, menus: &mut PluginMenus, plan: MenuPlan) {
    if menus.shown.plan == plan {
        return;
    }
    let old = std::mem::take(&mut menus.shown);
    let bar = app.menu();
    for (submenu, entry) in &old.added {
        let _ = submenu.remove(entry);
    }
    if let Some(bar) = &bar {
        for menu in &old.menus {
            let _ = bar.remove(menu);
        }
    }
    let Some(bar) = bar else {
        // No menu bar is attached (Windows and Linux): nothing to draw.
        menus.shown.plan = plan;
        return;
    };
    let mut added = Vec::new();
    for root in &plan.roots {
        let Some(MenuItemKind::Submenu(submenu)) = bar.get(root.submenu) else {
            continue;
        };
        let tail = if root.submenu == "submenu:window" {
            window_list_len(app)
        } else {
            0
        };
        for entry in &root.entries {
            let Ok(item) = build(app, entry) else {
                continue;
            };
            let len = submenu.items().map_or(0, |items| items.len());
            if submenu.insert(&item, insert_position(len, tail)).is_ok() {
                added.push((submenu.clone(), item));
            }
        }
    }
    let mut at = bar
        .items()
        .ok()
        .and_then(|items| {
            items
                .iter()
                .position(|i| i.id().as_ref() == "submenu:window")
        })
        .unwrap_or_else(|| bar.items().map_or(0, |items| items.len()));
    let mut top = Vec::new();
    for own in &plan.menus {
        let Ok(submenu) = Submenu::with_id(app, own.id.as_str(), &own.title, true) else {
            continue;
        };
        for entry in &own.entries {
            if let Ok(item) = build(app, entry) {
                let _ = submenu.append(&item);
            }
        }
        if bar.insert(&submenu, at).is_ok() {
            at += 1;
            top.push(submenu);
        }
    }
    menus.shown = Shown {
        plan,
        added,
        menus: top,
    };
}

/// How many entries at the end of the Window menu are its list of open
/// windows, which `rebuild_window_menu_tail` removes by counting.
fn window_list_len(app: &tauri::AppHandle) -> usize {
    app.try_state::<Mutex<crate::WindowMenuState>>()
        .map_or(0, |state| {
            state
                .lock()
                .map_or(0, |window_menu| window_menu.dynamic_count)
        })
}

/// The shell's own "More plugin commands…" item, labeled in the menu's
/// language now (it is not in the menu bar to be relabeled while unused).
fn more_item(app: &tauri::AppHandle) -> tauri::Result<MenuItemKind<Wry>> {
    let item = app
        .try_state::<Mutex<crate::MenuHandles>>()
        .and_then(|state| {
            state
                .lock()
                .ok()
                .and_then(|handles| handles.items.get(MORE_ID).cloned())
        })
        .ok_or_else(|| tauri::Error::AssetNotFound(MORE_ID.to_string()))?;
    item.set_text(crate::current_menu_labels(app).get(MORE_ID))?;
    Ok(MenuItemKind::MenuItem(item))
}

/// One native entry.
fn build(app: &tauri::AppHandle, entry: &Entry) -> tauri::Result<MenuItemKind<Wry>> {
    Ok(match entry {
        Entry::Item { id, .. } if id == MORE_ID => more_item(app)?,
        Entry::Item { id, label, enabled } => MenuItemKind::MenuItem(
            MenuItemBuilder::with_id(id.as_str(), label)
                .enabled(*enabled)
                .build(app)?,
        ),
        Entry::Check { id, label, checked } => MenuItemKind::Check(
            CheckMenuItemBuilder::with_id(id.as_str(), label)
                .checked(*checked)
                .build(app)?,
        ),
        Entry::Separator => MenuItemKind::Predefined(PredefinedMenuItem::separator(app)?),
        Entry::Submenu { label, entries } => {
            let submenu = Submenu::new(app, label, true)?;
            for entry in entries {
                if let Ok(item) = build(app, entry) {
                    let _ = submenu.append(&item);
                }
            }
            MenuItemKind::Submenu(submenu)
        }
    })
}

#[cfg(test)]
#[path = "plugin_menus_tests.rs"]
mod tests;
