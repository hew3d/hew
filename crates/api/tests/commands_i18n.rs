//! `hew.i18n.set_locale` at the dispatcher (M5 D40, D53). Only the page's
//! plugin host performs it, for a running plugin's own connection: it
//! stores the plugin's language override under `hew.i18n.locale` in the
//! plugin's own storage. A frame that reaches the kernel from anywhere
//! else is refused `host_capability_missing` in a preview build once its
//! params check out, `preview_only` in production. It needs no permission
//! and works in Shop Mode. Run in both configurations.
//!
//! Whether the tag is well formed (at most 35 characters) is the host's to
//! judge, with `invalid_params`: the kernel checks only the shape of the
//! params, a string or null under `locale`.

use api::preview::{PREVIEW_BUILD, PREVIEW_ONLY};
use api::{
    Connection, DispatchOutcome, Grant, NoHost, Permission, Registry, Request, RequestId, Response,
    codes,
};
use kernel::Document;
use serde_json::{Value, json};

const METHOD: &str = "hew.i18n.set_locale";

/// Params that check out, including tags the host will refuse.
fn valid() -> Vec<Value> {
    vec![
        json!({ "locale": "de" }),
        json!({ "locale": "pt-BR" }),
        json!({ "locale": null }),
        json!({ "locale": "not a tag!" }),
        json!({ "locale": "x".repeat(80) }),
    ]
}

fn callers() -> Vec<(&'static str, Grant)> {
    let read = || [Permission::ModelRead].into_iter().collect();
    vec![
        ("live socket", Grant::app()),
        ("CLI and MCP", Grant::core()),
        (
            "plugin without any permission",
            Grant::plugin("com.example.i18n", Some("doc_1"), Default::default()),
        ),
        (
            "plugin",
            Grant::plugin("com.example.i18n", Some("doc_1"), read()),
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
fn set_locale_from_outside_the_plugin_host_is_refused_and_changes_nothing() {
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

/// The registry row: no permission, no document change, declared to be
/// answered by the host, and not refused in Shop Mode.
#[test]
fn the_set_locale_row_needs_no_permission_and_is_not_refused_in_shop() {
    let registry = Registry::reference();
    let decl = registry
        .get(METHOD)
        .expect("hew.i18n.set_locale is declared");
    assert_eq!(decl.permission, Permission::Always);
    assert!(!decl.mutates_document);
    assert!(decl.implemented);
    assert!(
        decl.refusals.iter().any(|r| r == "host_capability_missing"),
        "{:?}",
        decl.refusals
    );
    assert!(
        !decl.refusals.iter().any(|r| r == "not_available_in_shop"),
        "it works in Shop Mode: {:?}",
        decl.refusals
    );
    let declared: Vec<&str> = registry
        .commands()
        .filter(|c| c.name.starts_with("hew.i18n."))
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(declared, [METHOD], "no other hew.i18n command is added");
}

#[cfg(hew_preview)]
#[test]
fn bad_set_locale_params_are_invalid_params() {
    let registry = Registry::protocol_1();
    let (mut conn, mut doc) = session(&registry, Grant::app());
    for params in [
        json!({}),
        json!([]),
        json!({ "locale": 5 }),
        json!({ "locale": ["de"] }),
        json!({ "locale": "de", "also": true }),
    ] {
        let r = dispatch(&mut conn, &registry, &mut doc, METHOD, params.clone());
        assert_eq!(
            r.error.as_ref().map(|e| e.code),
            Some(codes::INVALID_PARAMS),
            "{params}: {r:?}"
        );
    }
}
