//! `hew.ui.sheet.refresh` at the dispatcher (M5 D48, D53, D54). Only the
//! page's plugin host performs it, for a running plugin's own connection:
//! it asks Shop Mode to read a plugin's list again. A frame that reaches
//! the kernel from anywhere else is refused `host_capability_missing` in a
//! preview build once its params check out, `preview_only` in production.
//! It needs no permission and works in Shop Mode, so unlike the other
//! `hew.ui.*` rows it does not declare `not_available_in_shop`. The host
//! refuses `unknown_sheet` (declared on the row, `api-only` in the ledger)
//! for a sheet the plugin's manifest does not declare. Run in both
//! configurations.

use api::preview::{PREVIEW_BUILD, PREVIEW_ONLY};
use api::registry::CommandClass;
use api::{
    Connection, DispatchOutcome, Grant, NoHost, Permission, Registry, Request, RequestId, Response,
    codes,
};
use kernel::Document;
use serde_json::{Value, json};

const METHOD: &str = "hew.ui.sheet.refresh";

/// Params that check out. The host, not the kernel, knows which sheets the
/// plugin declares, so a sheet no manifest has still reaches the host.
fn valid() -> Vec<Value> {
    vec![
        json!({ "sheet": "list" }),
        json!({ "sheet": "label-list" }),
        json!({ "sheet": "never-declared" }),
    ]
}

fn callers() -> Vec<(&'static str, Grant)> {
    let read = || [Permission::ModelRead].into_iter().collect();
    vec![
        ("live socket", Grant::app()),
        ("CLI and MCP", Grant::core()),
        (
            "plugin without any permission",
            Grant::plugin("com.example.sheets", Some("doc_1"), Default::default()),
        ),
        (
            "plugin",
            Grant::plugin("com.example.sheets", Some("doc_1"), read()),
        ),
        ("connected app", Grant::connected_app("pair-1", read())),
    ]
}

fn dispatch(
    conn: &mut Connection,
    registry: &Registry,
    doc: &mut Document,
    method: &str,
    params: Value,
) -> Response {
    let request = Request {
        document: None,
        jsonrpc: "2.0".to_string(),
        id: Some(RequestId::Number(1)),
        method: method.to_string(),
        params: Some(params),
    };
    match conn.dispatch(registry, doc, &mut NoHost, request) {
        DispatchOutcome::Reply(r) | DispatchOutcome::DryRun(r) => r,
        other => panic!("{method}: expected a reply, got {other:?}"),
    }
}

fn session(registry: &Registry, grant: Grant) -> (Connection, Document) {
    let mut doc = Document::new();
    let mut conn = Connection::new(grant, "commands-ui");
    for (method, params) in [
        ("hew.meta.hello", json!({ "protocol": 1 })),
        ("hew.doc.attach", json!({})),
    ] {
        let r = dispatch(&mut conn, registry, &mut doc, method, params);
        assert!(r.error.is_none(), "{method}: {:?}", r.error);
    }
    (conn, doc)
}

fn refusal_name(r: &Response) -> Option<&str> {
    let e = r.error.as_ref()?;
    (e.code == codes::REFUSED).then_some(())?;
    e.data.as_ref()?.get("refusal")?.as_str()
}

#[test]
fn sheet_refresh_from_outside_the_plugin_host_is_refused_and_changes_nothing() {
    let registry = Registry::protocol_1();
    let expected = if PREVIEW_BUILD {
        "host_capability_missing"
    } else {
        PREVIEW_ONLY
    };
    for (caller, grant) in callers() {
        let (mut conn, mut doc) = session(&registry, grant);
        let before = doc.history_generation();
        for params in valid() {
            let plain = dispatch(&mut conn, &registry, &mut doc, METHOD, params.clone());
            assert_eq!(
                refusal_name(&plain),
                Some(expected),
                "{caller} {params}: {plain:?}"
            );
            let wrapped = dispatch(
                &mut conn,
                &registry,
                &mut doc,
                "hew.doc.transact",
                json!({ "commands": [{ "method": METHOD, "params": params }] }),
            );
            assert_eq!(
                refusal_name(&wrapped),
                Some(expected),
                "{caller} {params} in a transaction: {wrapped:?}"
            );
        }
        assert_eq!(doc.history_generation(), before, "{caller}");
    }
}

/// The registry row: no permission, no document change, solitary like every
/// `hew.ui.*` command, answered by the host, refusing `unknown_sheet`, and
/// not refused in Shop Mode.
#[test]
fn the_sheet_refresh_row_needs_no_permission_and_is_not_refused_in_shop() {
    let registry = Registry::reference();
    let decl = registry
        .get(METHOD)
        .expect("hew.ui.sheet.refresh is declared");
    assert_eq!(decl.class, CommandClass::Solitary);
    assert_eq!(decl.permission, Permission::Always);
    assert!(!decl.mutates_document);
    assert!(decl.implemented);
    for name in ["host_capability_missing", "unknown_sheet"] {
        assert!(
            decl.refusals.iter().any(|r| r == name),
            "{name} is declared: {:?}",
            decl.refusals
        );
    }
    assert!(
        !decl.refusals.iter().any(|r| r == "not_available_in_shop"),
        "it works in Shop Mode: {:?}",
        decl.refusals
    );
}

#[cfg(hew_preview)]
#[test]
fn bad_sheet_refresh_params_are_invalid_params() {
    let registry = Registry::protocol_1();
    let (mut conn, mut doc) = session(&registry, Grant::app());
    for params in [
        json!({}),
        json!([]),
        json!({ "sheet": 5 }),
        json!({ "sheet": null }),
        json!({ "sheet": "" }),
        json!({ "sheet": "List" }),
        json!({ "sheet": "-a" }),
        json!({ "sheet": "x".repeat(65) }),
        json!({ "sheet": "list", "also": true }),
    ] {
        let r = dispatch(&mut conn, &registry, &mut doc, METHOD, params.clone());
        assert_eq!(
            r.error.as_ref().map(|e| e.code),
            Some(codes::INVALID_PARAMS),
            "{params}: {r:?}"
        );
    }
}
