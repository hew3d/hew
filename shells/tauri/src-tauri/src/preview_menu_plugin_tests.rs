//! Specs for the native menu items plugins add at run time: the pruner's
//! prefix rule and the menu-event routing. They run in both builds.

use super::*;

const MAIN_RS: &str = include_str!("main.rs");
const CARGO_TOML: &str = include_str!("../Cargo.toml");
const CONFIRM_RS: &str = include_str!("preview_only/confirm.rs");

const PLUGIN_IDS: [&str; 4] = [
    "plugin:com.example.alpha:mark",
    "plugin:com.example.alpha:tool:pick",
    "plugin-toolbar:com.example.alpha:main",
    // The prefix alone decides: nothing a plugin item could be named
    // slips past the wall.
    "plugin:file-save",
];

const OTHER_IDS: [&str; 7] = [
    "file-save",
    "plugin",
    "plugins",
    "plugins:x",
    "plugin-toolbar",
    "libmenu:plugin:x",
    "recent:/home/a/plugin:x.hew",
];

#[test]
fn plugin_ids_are_known_by_their_two_prefixes() {
    for id in PLUGIN_IDS {
        assert!(is_plugin_menu_id(id), "{id}");
    }
    for id in OTHER_IDS {
        assert!(!is_plugin_menu_id(id), "{id}");
    }
}

#[test]
fn the_wall_gates_every_plugin_id() {
    for id in PLUGIN_IDS {
        assert!(native_id_gated(id), "{id}");
        assert_eq!(blocks_event(id), WALL_ON, "{id}");
    }
    for id in OTHER_IDS {
        assert!(!native_id_gated(id), "{id}");
    }
}

#[test]
fn the_pruner_removes_plugin_items_by_prefix() {
    let item = |s: &str| Node::Item(s.to_string());
    let bar = vec![Node::Submenu {
        id: "submenu:edit".to_string(),
        children: vec![
            item("a"),
            item("b"),
            Node::Separator,
            item("plugin:com.example.alpha:mark"),
            item("plugin-toolbar:com.example.alpha:main"),
        ],
    }];
    let (plan, lone) = plan(&bar, &native_id_gated);
    assert!(lone.is_empty());
    assert_eq!(
        apply_to_nodes(&bar, &plan),
        vec![Node::Submenu {
            id: "submenu:edit".to_string(),
            children: vec![item("a"), item("b")],
        }]
    );
}

#[test]
fn a_plugin_event_is_forwarded_or_dropped_and_nothing_else_is_touched() {
    for id in PLUGIN_IDS {
        assert_eq!(plugin_event(id, false), PluginEvent::Forward, "{id}");
        assert_eq!(plugin_event(id, true), PluginEvent::Dropped, "{id}");
    }
    for id in OTHER_IDS {
        for wall in [false, true] {
            assert_eq!(plugin_event(id, wall), PluginEvent::NotPlugin, "{id}");
        }
    }
}

/// The arm sits after the Library's own ids and before the guard for a
/// focused auxiliary window, which would drop an id it does not list: a
/// plugin event goes to the last-focused document window whatever has
/// focus.
#[test]
fn the_menu_handler_routes_plugin_events_before_the_auxiliary_window_guard() {
    let handler = &MAIN_RS[MAIN_RS.find(".on_menu_event(").expect("the handler")..];
    let handler = &handler[..handler.find(".build(").expect("the handler ends")];
    let libmenu = handler.find("strip_prefix(\"libmenu:\")").expect("libmenu");
    let arm = handler
        .find("preview_menu::plugin_event(id, preview_menu::WALL_ON)")
        .expect("the plugin arm");
    let guard = handler
        .find("!is_document_window_label(focused.label())")
        .expect("the auxiliary-window guard");
    assert!(libmenu < arm && arm < guard);
    let arm = &handler[arm..guard];
    assert!(arm.contains("PluginEvent::Dropped"));
    assert!(arm.contains("PluginEvent::Forward"));
    // The id travels unchanged, to one window.
    assert!(arm.contains("emit_to_active(app, \"menu-action\", id)"));
}

#[test]
fn the_push_command_is_a_loader_shell_command() {
    let registry: serde_json::Value =
        serde_json::from_str(REGISTRY_JSON).expect("preview-features.json does not parse");
    let listed = registry["features"]
        .as_array()
        .expect("features")
        .iter()
        .filter_map(|f| f["loader"]["shellCommands"].as_array())
        .flatten()
        .any(|c| c.as_str() == Some("plugin_set_menus"));
    assert!(listed, "plugin_set_menus is not in loader.shellCommands");
}

/// macOS confirms are Hew's own `NSAlert`, with Cancel the default. The
/// module compiles only on macOS, so what can be checked everywhere is
/// what it is built from; the behavior is checked on a Mac.
#[test]
fn the_macos_confirm_is_an_nsalert() {
    let dependency = CARGO_TOML
        .lines()
        .find(|l| l.starts_with("objc2-app-kit"))
        .expect("the objc2-app-kit dependency");
    assert!(dependency.contains("\"NSAlert\""), "{dependency}");

    let at = CONFIRM_RS
        .find("#[cfg(target_os = \"macos\")]\nmod platform {")
        .expect("the macOS confirm module");
    let module = &CONFIRM_RS[at..];
    let module = &module[..module.find("\n}\n").expect("the module closes")];
    assert!(module.contains("NSAlert"));
    // The main thread shows the alert; asked there, the answer is no.
    assert!(module.contains("MainThreadMarker"));
    assert!(module.contains("run_on_main_thread"));
    // Return and Escape both answer no: Cancel holds Return, and a second
    // button holds Escape and clicks Cancel (one button holds one key).
    assert!(module.contains(r#"cancel.setKeyEquivalent(&NSString::from_str("\r"))"#));
    assert!(module.contains(r#"escape.setKeyEquivalent(&NSString::from_str("\u{1b}"))"#));
    assert!(module.contains("sel!(performClick:)"));
    // The Escape button draws nothing but is not hidden (a hidden button
    // takes no key), and Cancel holds the focus, so Space answers no.
    assert!(module.contains("escape.setTransparent(true)"));
    assert!(!module.contains("setHidden"));
    let layout = module.find("alert.layout()").expect("an early layout");
    let focus = module
        .find("makeFirstResponder(Some(cancel_responder))")
        .expect("Cancel is given the focus");
    let run = module.find("alert.runModal()").expect("the alert runs");
    assert!(
        layout < focus && focus < run,
        "focus is set after layout and before the run"
    );
    // The dialog plugin's box takes Enter as yes.
    assert!(!module.contains("tauri_plugin_dialog"));
    assert!(!module.contains("DialogExt"));
}
