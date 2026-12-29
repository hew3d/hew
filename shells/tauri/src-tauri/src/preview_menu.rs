//! The Preview wall in the native menu (docs/dev/DEVELOPMENT.md "Preview
//! features"). On macOS the native menu is the only menu, so a production
//! build (built without `HEW_PREVIEW=1`, so without `cfg(hew_preview)`)
//! must hold no item of a Preview feature.
//!
//! What is gated comes from `preview-features.json` at the repo root, the
//! same file the app and `crates/api` read: an item is gated when the app
//! action it dispatches ([`crate::menu_action_for`]) is in some entry's
//! `actions`. The menu is built in full (so its source stays one static
//! chain per submenu) and then pruned by [`wall_off`] before it is
//! attached:
//!
//! - every gated item goes;
//! - a submenu left empty goes;
//! - a submenu the wall leaves with a single item goes too, item and all
//!   (Object ▸ Smooth ▸ Off alone: production reaches "turn Smooth off"
//!   from Object Info instead);
//! - in every submenu that lost something, separators that would lead,
//!   trail, or double up go.
//!
//! A gated id that arrives as a menu event anyway is dropped
//! ([`blocks_event`]). A preview build prunes nothing.

use std::collections::BTreeSet;
use std::sync::OnceLock;
use tauri::menu::{Menu, MenuItemKind, Submenu};
use tauri::Runtime;

/// Whether this build prunes: a production build does, a preview build
/// does not.
pub const WALL_ON: bool = !cfg!(hew_preview);

const REGISTRY_JSON: &str = include_str!("../../../../preview-features.json");

#[derive(serde::Deserialize)]
struct RegistryFile {
    features: Vec<Feature>,
}

#[derive(serde::Deserialize)]
struct Feature {
    actions: Vec<String>,
}

/// Every app action some registry entry gates.
fn gated_actions() -> &'static BTreeSet<String> {
    static ACTIONS: OnceLock<BTreeSet<String>> = OnceLock::new();
    ACTIONS.get_or_init(|| {
        serde_json::from_str::<RegistryFile>(REGISTRY_JSON)
            .expect("preview-features.json does not parse")
            .features
            .into_iter()
            .flat_map(|f| f.actions)
            .collect()
    })
}

/// Whether the native item `id` belongs to a Preview feature: an item whose
/// action (or the id itself, for an item that dispatches none) is in the
/// registry. A plugin's item is in no static chain and is not a Preview
/// feature ([`is_plugin_menu_id`]).
pub fn native_id_gated(id: &str) -> bool {
    let action = crate::menu_action_for(id).unwrap_or(id);
    gated_actions().contains(action)
}

/// Whether a menu event for `id` is dropped: in a production build, every
/// gated id.
pub fn blocks_event(id: &str) -> bool {
    WALL_ON && native_id_gated(id)
}

/// Whether `id` is a native item a plugin contributed (`plugin:`) or a
/// plugin toolbar's check item (`plugin-toolbar:`). Such items are made at
/// run time and are in no static chain, so `on_menu_event` routes them by
/// prefix.
pub fn is_plugin_menu_id(id: &str) -> bool {
    id.starts_with("plugin:") || id.starts_with("plugin-toolbar:")
}

#[cfg(test)]
#[path = "preview_menu_plugin_tests.rs"]
mod plugin_tests;

/// One menu entry, as the planner sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    Item(String),
    Separator,
    Submenu { id: String, children: Vec<Node> },
}

impl Node {
    fn id(&self) -> Option<&str> {
        match self {
            Node::Item(id) | Node::Submenu { id, .. } => Some(id),
            Node::Separator => None,
        }
    }
}

/// What to remove from one menu level: positions (into the level as
/// built), and the plans of the submenus kept at this level.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub remove: Vec<usize>,
    pub inner: Vec<(usize, Plan)>,
}

impl Plan {
    fn is_empty(&self) -> bool {
        self.remove.is_empty() && self.inner.is_empty()
    }
}

/// Plans one level. Returns the plan, how many entries (not separators)
/// survive, and whether the level lost any. `lone` collects the single
/// survivors of submenus the wall reduced to one entry.
fn plan_level(
    nodes: &[Node],
    gated: &dyn Fn(&str) -> bool,
    lone: &mut Vec<String>,
) -> (Plan, usize, bool) {
    let mut remove: BTreeSet<usize> = BTreeSet::new();
    let mut inner = Vec::new();
    for (i, node) in nodes.iter().enumerate() {
        match node {
            Node::Item(id) if gated(id) => {
                remove.insert(i);
            }
            Node::Submenu { id, .. } if gated(id) => {
                remove.insert(i);
            }
            Node::Submenu { children, .. } => {
                let (plan, kept, reduced) = plan_level(children, gated, lone);
                if reduced && kept <= 1 {
                    if kept == 1 {
                        let survivor = children
                            .iter()
                            .enumerate()
                            .find(|(j, c)| c.id().is_some() && !plan.remove.contains(j))
                            .and_then(|(_, c)| c.id())
                            .expect("one entry survives");
                        lone.push(survivor.to_string());
                    }
                    remove.insert(i);
                } else if !plan.is_empty() {
                    inner.push((i, plan));
                }
            }
            _ => {}
        }
    }
    let reduced = !remove.is_empty();
    if reduced {
        // Separators among the survivors: none first, none last, never
        // two together.
        let mut last_kept_was_separator = true; // a leading one goes
        let mut pending: Option<usize> = None;
        for (i, node) in nodes.iter().enumerate() {
            if remove.contains(&i) {
                continue;
            }
            match node {
                Node::Separator if last_kept_was_separator => {
                    remove.insert(i);
                }
                Node::Separator => {
                    last_kept_was_separator = true;
                    pending = Some(i);
                }
                _ => {
                    last_kept_was_separator = false;
                    pending = None;
                }
            }
        }
        if let Some(trailing) = pending {
            remove.insert(trailing);
        }
    }
    let kept = nodes
        .iter()
        .enumerate()
        .filter(|(i, n)| !remove.contains(i) && n.id().is_some())
        .count();
    (
        Plan {
            remove: remove.into_iter().collect(),
            inner,
        },
        kept,
        reduced,
    )
}

/// Plans a whole menu bar: what to remove, and the ids the single-survivor
/// rule removed with their submenu.
pub fn plan(nodes: &[Node], gated: &dyn Fn(&str) -> bool) -> (Plan, Vec<String>) {
    let mut lone = Vec::new();
    let (plan, _, _) = plan_level(nodes, gated, &mut lone);
    (plan, lone)
}

/// `nodes` with `plan` applied: what [`wall_off`] does to a real menu.
#[cfg(test)]
fn apply_to_nodes(nodes: &[Node], plan: &Plan) -> Vec<Node> {
    nodes
        .iter()
        .enumerate()
        .filter(|(i, _)| !plan.remove.contains(i))
        .map(
            |(i, n)| match (n, plan.inner.iter().find(|(j, _)| *j == i)) {
                (Node::Submenu { id, children }, Some((_, p))) => Node::Submenu {
                    id: id.clone(),
                    children: apply_to_nodes(children, p),
                },
                _ => n.clone(),
            },
        )
        .collect()
}

fn node_of<R: Runtime>(item: &MenuItemKind<R>) -> tauri::Result<Node> {
    Ok(match item {
        MenuItemKind::Submenu(s) => Node::Submenu {
            id: s.id().0.clone(),
            children: s
                .items()?
                .iter()
                .map(node_of)
                .collect::<tauri::Result<_>>()?,
        },
        // A separator is the predefined item with no text.
        MenuItemKind::Predefined(p) if p.text()?.is_empty() => Node::Separator,
        MenuItemKind::Predefined(p) => Node::Item(p.id().0.clone()),
        MenuItemKind::MenuItem(m) => Node::Item(m.id().0.clone()),
        MenuItemKind::Check(c) => Node::Item(c.id().0.clone()),
        MenuItemKind::Icon(i) => Node::Item(i.id().0.clone()),
    })
}

fn apply_to_submenu<R: Runtime>(submenu: &Submenu<R>, plan: &Plan) -> tauri::Result<()> {
    let items = submenu.items()?;
    for (i, inner) in &plan.inner {
        if let Some(MenuItemKind::Submenu(s)) = items.get(*i) {
            apply_to_submenu(s, inner)?;
        }
    }
    for i in plan.remove.iter().rev() {
        submenu.remove_at(*i)?;
    }
    Ok(())
}

/// Prunes a production build's menu bar (see the module doc); a no-op in a
/// preview build. Run once, after the menu is built and before it is
/// attached.
pub fn wall_off<R: Runtime>(menu: &Menu<R>) -> tauri::Result<()> {
    if !WALL_ON {
        return Ok(());
    }
    let items = menu.items()?;
    let nodes = items
        .iter()
        .map(node_of)
        .collect::<tauri::Result<Vec<_>>>()?;
    let (plan, _) = plan(&nodes, &native_id_gated);
    for (i, inner) in &plan.inner {
        if let Some(MenuItemKind::Submenu(s)) = items.get(*i) {
            apply_to_submenu(s, inner)?;
        }
    }
    for i in plan.remove.iter().rev() {
        menu.remove_at(*i)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    const MAIN_RS: &str = include_str!("main.rs");

    /// The `.item(&x)` / `.separator()` chain of every
    /// `let x = SubmenuBuilder::with_id(handle, "<id>", ...)...build()?` in
    /// main.rs, by variable: `(submenu id, entries)` with `None` for a
    /// separator.
    fn submenu_chains() -> BTreeMap<String, (String, Vec<Option<String>>)> {
        let mut out = BTreeMap::new();
        let mut rest = MAIN_RS;
        while let Some(at) = rest.find("SubmenuBuilder::with_id(") {
            let head = &rest[..at];
            let var = head
                .rfind("let ")
                .map(|l| head[l + 4..].trim_end())
                .and_then(|s| s.strip_suffix('='))
                .map(|s| s.trim().to_string());
            let body = &rest[at..];
            let end = body.find(".build()?").unwrap_or(body.len());
            let chain = &body[..end];
            rest = &body[end..];
            let (Some(var), Some(id)) = (var, chain.split('"').nth(1)) else {
                continue;
            };
            if var.contains(char::is_whitespace) {
                continue;
            }
            let mut entries = Vec::new();
            let mut s = chain;
            loop {
                let item = s.find(".item(&");
                let sep = s.find(".separator()");
                match (item, sep) {
                    (Some(i), sep) if sep.is_none_or(|p| i < p) => {
                        let tail = &s[i + 7..];
                        let close = tail.find(')').expect("closing paren");
                        let var = tail[..close].trim();
                        // `.item(&PredefinedMenuItem::separator(handle)?)`
                        // is a separator written out.
                        entries.push(if var.starts_with("PredefinedMenuItem::separator") {
                            None
                        } else {
                            Some(var.to_string())
                        });
                        s = &tail[close..];
                    }
                    (_, Some(p)) => {
                        entries.push(None);
                        s = &s[p + 12..];
                    }
                    _ => break,
                }
            }
            out.insert(var, (id.to_string(), entries));
        }
        out
    }

    /// The native id an item variable is bound to in main.rs.
    fn item_id(var: &str) -> Option<String> {
        let at = MAIN_RS.find(&format!("let {var} ="))?;
        let tail = &MAIN_RS[at..];
        let stmt = &tail[..tail.find(";")?];
        for ctor in [
            "check_item(",
            "gated_item(",
            "edit_item(",
            "MenuItemBuilder::with_id(",
        ] {
            if let Some(c) = stmt.find(ctor) {
                return stmt[c..].split('"').nth(1).map(str::to_string);
            }
        }
        None
    }

    fn tree(var: &str, chains: &BTreeMap<String, (String, Vec<Option<String>>)>) -> Node {
        match chains.get(var) {
            Some((id, entries)) => Node::Submenu {
                id: id.clone(),
                children: entries
                    .iter()
                    .map(|e| match e {
                        None => Node::Separator,
                        Some(v) => tree(v, chains),
                    })
                    .collect(),
            },
            None => Node::Item(item_id(var).unwrap_or_else(|| format!("?{var}"))),
        }
    }

    /// The menu bar main.rs assembles, as the planner sees it.
    fn menu_bar() -> Vec<Node> {
        let chains = submenu_chains();
        let at = MAIN_RS
            .find("let menu = MenuBuilder::new(handle)")
            .expect("the menu bar is assembled");
        let tail = &MAIN_RS[at..];
        let chain = &tail[..tail.find(".build()?").expect("built")];
        chain
            .split(".item(&")
            .skip(1)
            .map(|s| tree(s[..s.find(')').expect("paren")].trim(), &chains))
            .collect()
    }

    fn ids(nodes: &[Node], out: &mut Vec<String>) {
        for n in nodes {
            if let Some(id) = n.id() {
                out.push(id.to_string());
            }
            if let Node::Submenu { children, .. } = n {
                ids(children, out);
            }
        }
    }

    /// Whether submenu `id` is built with no entries in main.rs.
    fn filled_at_run_time(id: &str) -> bool {
        submenu_chains()
            .values()
            .any(|(sid, entries)| sid == id && entries.is_empty())
    }

    fn check_shape(nodes: &[Node], path: &str) {
        for n in nodes {
            if let Node::Submenu { id, children } = n {
                let here = format!("{path} > {id}");
                // Open Recent and the like are filled at run time; only a
                // submenu built with entries must keep one.
                if children.is_empty() && filled_at_run_time(id) {
                    continue;
                }
                assert!(!children.is_empty(), "{here} is empty");
                assert_ne!(
                    children.first(),
                    Some(&Node::Separator),
                    "{here} leads with a separator"
                );
                assert_ne!(
                    children.last(),
                    Some(&Node::Separator),
                    "{here} ends with a separator"
                );
                for w in children.windows(2) {
                    assert!(
                        !(w[0] == Node::Separator && w[1] == Node::Separator),
                        "{here} has two separators together"
                    );
                }
                check_shape(children, &here);
            }
        }
    }

    fn render(nodes: &[Node], depth: usize, out: &mut String) {
        for n in nodes {
            match n {
                Node::Separator => out.push_str(&format!("{}-\n", "  ".repeat(depth))),
                Node::Item(id) => out.push_str(&format!("{}{id}\n", "  ".repeat(depth))),
                Node::Submenu { id, children } => {
                    out.push_str(&format!("{}{id}\n", "  ".repeat(depth)));
                    render(children, depth + 1, out);
                }
            }
        }
    }

    #[test]
    fn the_wall_is_on_only_in_a_production_build() {
        assert_eq!(WALL_ON, !cfg!(hew_preview));
        assert!(!gated_actions().is_empty());
    }

    /// The production menu bar, computed from main.rs and the registry in
    /// either build: no gated item anywhere, no empty submenu, no stray
    /// separator, and the single-survivor rule removes only what the
    /// maintainer agreed to (a tripwire: a new case is a decision, not a
    /// silent side effect). `--nocapture` prints the chains.
    #[test]
    fn the_production_menu_holds_no_preview_item_and_reads_cleanly() {
        let bar = menu_bar();
        let mut before = Vec::new();
        ids(&bar, &mut before);
        let gated: Vec<&String> = before.iter().filter(|id| native_id_gated(id)).collect();
        assert!(!gated.is_empty(), "the registry gates no native item");

        let (plan, lone) = plan(&bar, &native_id_gated);
        assert_eq!(lone, vec!["object-smooth-off".to_string()]);
        let after = apply_to_nodes(&bar, &plan);
        let mut kept = Vec::new();
        ids(&after, &mut kept);
        for id in &kept {
            assert!(!native_id_gated(id), "{id} survives");
        }
        check_shape(&after, "menu");
        // Nothing outside the wall moved: every surviving id was in the
        // built menu, and every removed one is gated, a lone survivor, or a
        // submenu the wall emptied.
        let removed: Vec<&String> = before.iter().filter(|id| !kept.contains(id)).collect();
        for id in removed {
            assert!(
                native_id_gated(id) || lone.contains(id) || id.starts_with("submenu:"),
                "{id} was removed but is not a Preview item"
            );
        }
        let mut printed = String::new();
        render(&after, 0, &mut printed);
        println!("{printed}");
    }

    #[test]
    fn the_planner_cleans_separators_and_drops_reduced_submenus() {
        let item = |s: &str| Node::Item(s.to_string());
        let sub = |id: &str, children: Vec<Node>| Node::Submenu {
            id: id.to_string(),
            children,
        };
        let gated = |id: &str| id.starts_with('g');
        let bar = vec![sub(
            "m",
            vec![
                item("g1"),
                Node::Separator,
                item("a"),
                Node::Separator,
                sub("s1", vec![item("g2"), item("g3")]),
                sub("s2", vec![item("keep"), Node::Separator, item("g4")]),
                Node::Separator,
                item("b"),
                Node::Separator,
                item("g5"),
            ],
        )];
        let (plan, lone) = plan(&bar, &gated);
        assert_eq!(lone, vec!["keep".to_string()]);
        assert_eq!(
            apply_to_nodes(&bar, &plan),
            vec![sub("m", vec![item("a"), Node::Separator, item("b")])]
        );
        // A menu with nothing gated is left exactly as it is, stray
        // separators included.
        let untouched = vec![sub("m", vec![Node::Separator, item("a"), Node::Separator])];
        let (kept, lone) = super::plan(&untouched, &gated);
        assert!(kept.is_empty() && lone.is_empty());
    }
}
