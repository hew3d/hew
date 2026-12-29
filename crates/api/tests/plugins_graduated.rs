//! The plugin commands are part of every build (GRADUATION-PLAN D43, D52):
//! no Preview entry names them, so each is declared, listed in the
//! capabilities and never refused `preview_only`. Run in both
//! configurations; the production one is the point.

use api::preview::{self, PREVIEW_ONLY};
use api::{Connection, DispatchOutcome, Grant, NoHost, Registry, Request, RequestId};
use kernel::Document;
use serde_json::json;

const COMMANDS: [&str; 21] = [
    "hew.plugin.list",
    "hew.plugin.dev",
    "hew.plugin.activity",
    "hew.plugin.console",
    "hew.plugin.reload",
    "hew.permissions.request",
    "hew.ui.toast",
    "hew.ui.open",
    "hew.ui.close",
    "hew.ui.window.set",
    "hew.ui.window.focus",
    "hew.ui.ask",
    "hew.ui.open_url",
    "hew.ui.sheet.refresh",
    "hew.i18n.set_locale",
    "hew.files.save_target",
    "hew.files.write",
    "hew.files.open",
    "hew.files.view_pdf",
    "hew.clipboard.read_text",
    "hew.clipboard.write_text",
];

#[test]
fn every_plugin_command_is_served_and_gated_by_nothing() {
    let served = Registry::protocol_1();
    for name in COMMANDS {
        assert!(preview::feature_of_command(name).is_none(), "{name}");
        let decl = served
            .get(name)
            .unwrap_or_else(|| panic!("{name} is not served"));
        assert!(
            !format!("{decl:?}").contains(PREVIEW_ONLY),
            "{name} still declares {PREVIEW_ONLY}"
        );
    }
}

#[test]
fn an_app_connection_is_offered_them_all() {
    let registry = Registry::protocol_1();
    let mut doc = Document::new();
    let mut conn = Connection::new(Grant::app(), "plugins-graduated");
    let mut call = |id: i64, method: &str, params| {
        let request = Request {
            document: None,
            jsonrpc: "2.0".to_string(),
            id: Some(RequestId::Number(id)),
            method: method.to_string(),
            params: Some(params),
        };
        match conn.dispatch(&registry, &mut doc, &mut NoHost, request) {
            DispatchOutcome::Reply(r) => r,
            other => panic!("expected a reply, got {other:?}"),
        }
    };
    call(1, "hew.meta.hello", json!({ "protocol": 1 }));
    let caps = call(2, "hew.meta.capabilities", json!({}));
    let listed: Vec<&str> = caps.result.as_ref().expect("capabilities answers")["commands"]
        .as_array()
        .expect("a command list")
        .iter()
        .filter_map(|c| c["name"].as_str())
        .collect();
    for name in COMMANDS {
        assert!(listed.contains(&name), "{name} is not listed");
    }
}

#[test]
fn the_registry_has_no_plugins_feature() {
    assert!(preview::features().iter().all(|f| f.id != "plugins"));
}
