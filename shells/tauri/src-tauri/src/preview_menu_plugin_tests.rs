//! Specs for the native menu items plugins add at run time, and for the
//! plugin commands being part of every build: nothing prunes or drops a
//! plugin item. They run in both builds.

use super::*;

const MAIN_RS: &str = include_str!("main.rs");
const CARGO_TOML: &str = include_str!("../Cargo.toml");
const CONFIRM_RS: &str = include_str!("plugins/confirm.rs");

const PLUGIN_IDS: [&str; 4] = [
    "plugin:com.example.alpha:mark",
    "plugin:com.example.alpha:tool:pick",
    "plugin-toolbar:com.example.alpha:main",
    // The prefix alone decides.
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
fn the_wall_gates_no_plugin_id() {
    for id in PLUGIN_IDS.iter().chain(OTHER_IDS.iter()) {
        assert!(!native_id_gated(id), "{id}");
        assert!(!blocks_event(id), "{id}");
    }
}

#[test]
fn the_pruner_keeps_plugin_items() {
    let item = |s: &str| Node::Item(s.to_string());
    let bar = vec![Node::Submenu {
        id: "submenu:edit".to_string(),
        children: vec![
            item("a"),
            Node::Separator,
            item("plugin:com.example.alpha:mark"),
            item("plugin-toolbar:com.example.alpha:main"),
        ],
    }];
    let (plan, lone) = plan(&bar, &native_id_gated);
    assert!(lone.is_empty());
    assert_eq!(apply_to_nodes(&bar, &plan), bar);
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
        .find("preview_menu::is_plugin_menu_id(id)")
        .expect("the plugin arm");
    let guard = handler
        .find("!is_document_window_label(focused.label())")
        .expect("the auxiliary-window guard");
    assert!(libmenu < arm && arm < guard);
    let arm = &handler[arm..guard];
    // Every build forwards it; no wall answers for it.
    assert!(
        !arm.contains("WALL_ON") && !arm.contains("Dropped"),
        "{arm}"
    );
    // The id travels unchanged, to one window.
    assert!(arm.contains("emit_to_active(app, \"menu-action\", id)"));
}

const PLUGIN_COMMANDS: [&str; 47] = [
    "plugin_list",
    "plugin_pick_package",
    "plugin_pick_dir",
    "plugin_stage_file",
    "plugin_stage_dir",
    "plugin_commit",
    "plugin_hold_pending",
    "plugin_set_enabled",
    "plugin_set_grant",
    "plugin_cancel_confirm",
    "plugin_uninstall",
    "plugin_rollback",
    "plugin_read_file",
    "plugin_storage_get",
    "plugin_storage_set",
    "plugin_storage_delete",
    "plugin_storage_list",
    "plugin_dev_mode",
    "plugin_set_dev_mode",
    "plugin_dev_review",
    "plugin_dev_request",
    "plugin_dev_request_dismiss",
    "plugin_host_present",
    "plugin_link_preconnect_off",
    "plugin_doc_storage_get",
    "plugin_doc_storage_set",
    "plugin_doc_storage_delete",
    "plugin_doc_storage_list",
    "plugin_report_state",
    "plugin_activity_read",
    "plugin_report_failures",
    "plugin_failures_read",
    "plugin_console_append",
    "plugin_console_read",
    "plugin_set_menus",
    "plugin_pick_save",
    "plugin_write_picked",
    "plugin_pick_open",
    "plugin_clipboard_read",
    "plugin_clipboard_write",
    "plugin_view_pdf",
    "plugin_index_view",
    "plugin_index_refresh",
    "plugin_index_start_check",
    "plugin_index_icon",
    "plugin_stage_index",
    "take_pending_package_notice",
];

#[test]
fn every_plugin_command_is_registered_in_every_build() {
    let start = MAIN_RS
        .find("tauri::generate_handler![")
        .expect("main.rs registers its commands with generate_handler!");
    let list = &MAIN_RS[start..start + MAIN_RS[start..].find("])").expect("the list closes")];
    let lines: Vec<&str> = list.lines().map(str::trim).collect();
    for name in PLUGIN_COMMANDS {
        let at = lines
            .iter()
            .position(|l| {
                l.starts_with("plugins::")
                    && l.trim_end_matches(',').rsplit("::").next() == Some(name)
            })
            .unwrap_or_else(|| panic!("{name} is not registered from mod plugins"));
        assert!(!lines[at - 1].starts_with("#[cfg("), "{name} is gated");
    }
}

/// The module is `plugins`, declared without a build gate, and the word
/// "preview_only" no longer names a folder.
#[test]
fn the_plugin_module_is_not_a_preview_module() {
    let lines: Vec<&str> = MAIN_RS.lines().map(str::trim).collect();
    let at = lines
        .iter()
        .position(|l| *l == "mod plugins;")
        .expect("main.rs declares mod plugins");
    assert!(!lines[at - 1].starts_with("#[cfg("));
    assert!(!MAIN_RS.contains("preview_only::"));
    let src = std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
    )
    .join("src");
    assert!(!src.join("preview_only").exists());
    assert!(src.join("plugins/mod.rs").exists());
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
