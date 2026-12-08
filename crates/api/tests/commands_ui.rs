//! `hew.ui.*` at the dispatcher. Only the page's plugin host performs
//! these, for a running plugin's own connection, so a frame that reaches
//! the kernel from anywhere else (the live socket, `hew-cli`, an MCP
//! agent, a connected app) is refused: `host_capability_missing` in a
//! preview build once its params check out, `preview_only` in production.
//! Run in both configurations.

use api::preview::{PREVIEW_BUILD, PREVIEW_ONLY};
use api::registry::CommandClass;
use api::{
    Connection, DispatchOutcome, Grant, NoHost, Permission, Registry, Request, RequestId, Response,
    codes,
};
use kernel::Document;
use serde_json::{Value, json};

/// Every `hew.ui.*` command with params that check out.
fn valid() -> Vec<(&'static str, Value)> {
    vec![
        ("hew.ui.toast", json!({ "text": "Done", "kind": "info" })),
        (
            "hew.ui.open",
            json!({ "window": "main", "params": { "rows": [1, 2] } }),
        ),
        ("hew.ui.close", json!({ "window": "main" })),
        (
            "hew.ui.window.set",
            json!({ "window": "main", "size": [640, 480], "position": "center", "title": "Parts" }),
        ),
        ("hew.ui.window.focus", json!({ "window": "main" })),
        (
            "hew.ui.ask",
            json!({ "title": "Options", "buttons": ["Run", "Cancel"], "fields": [
                { "id": "all", "kind": "check", "label": "Everything", "default": true },
                { "id": "name", "kind": "text", "label": "Name", "default": "", "placeholder": "Part" },
                { "id": "count", "kind": "number", "label": "Count", "default": 2, "min": 1, "max": 9, "step": 1 },
                { "id": "kerf", "kind": "length", "label": "Kerf", "default": 0.003 },
                { "id": "unit", "kind": "select", "label": "Unit", "options": ["a", "b"], "default": "b" }
            ] }),
        ),
        (
            "hew.ui.open_url",
            json!({ "url": "https://example.com/help" }),
        ),
        ("hew.ui.sheet.refresh", json!({ "sheet": "list" })),
    ]
}

/// The socket, the CLI and MCP, a plugin's frame the host did not answer,
/// and a connected app.
fn callers() -> Vec<(&'static str, Grant)> {
    let read = || [Permission::ModelRead].into_iter().collect();
    vec![
        ("live socket", Grant::app()),
        ("CLI and MCP", Grant::core()),
        (
            "plugin",
            Grant::plugin("com.example.ui", Some("doc_1"), read()),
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
fn a_ui_command_from_outside_the_plugin_host_is_refused() {
    let registry = Registry::protocol_1();
    let expected = if PREVIEW_BUILD {
        "host_capability_missing"
    } else {
        PREVIEW_ONLY
    };
    for (caller, grant) in callers() {
        let (mut conn, mut doc) = session(&registry, grant);
        let before = doc.history_generation();
        for (method, params) in valid() {
            let plain = dispatch(&mut conn, &registry, &mut doc, method, params.clone());
            assert_eq!(
                refusal_name(&plain),
                Some(expected),
                "{caller} {method}: {plain:?}"
            );
            let wrapped = dispatch(
                &mut conn,
                &registry,
                &mut doc,
                "hew.doc.transact",
                json!({ "commands": [{ "method": method, "params": params }] }),
            );
            assert_eq!(
                refusal_name(&wrapped),
                Some(expected),
                "{caller} {method} in a transaction: {wrapped:?}"
            );
        }
        assert_eq!(doc.history_generation(), before, "{caller}");
    }
}

/// The registry rows: no permission to grant, never read-only (so never in
/// a transaction with other commands or in a read-only surface), never a
/// history step.
#[test]
fn every_ui_command_is_solitary_and_needs_no_permission() {
    let registry = Registry::reference();
    let declared: Vec<&str> = registry
        .commands()
        .filter(|c| c.name.starts_with("hew.ui."))
        .map(|c| c.name.as_str())
        .collect();
    let mut named: Vec<&str> = valid().iter().map(|(m, _)| *m).collect();
    named.sort_unstable();
    assert_eq!(declared, named);
    for name in declared {
        let decl = registry.get(name).expect("declared");
        assert_eq!(decl.class, CommandClass::Solitary, "{name}");
        assert_eq!(decl.permission, Permission::Always, "{name}");
        assert!(!decl.mutates_document, "{name}");
        assert!(decl.implemented, "{name}");
        assert!(
            decl.refusals.iter().any(|r| r == "host_capability_missing"),
            "{name}"
        );
        assert_eq!(
            decl.refusals.iter().any(|r| r == "not_available_in_shop"),
            !matches!(name, "hew.ui.toast" | "hew.ui.ask" | "hew.ui.sheet.refresh"),
            "{name}: Shop shows messages, forms and its lists, and refuses the rest"
        );
    }
}

#[cfg(hew_preview)]
#[test]
fn bad_ui_params_are_invalid_params() {
    let field = |field: Value| json!({ "title": "T", "fields": [field] });
    let check = json!({ "id": "a", "kind": "check", "label": "A" });
    let cases: Vec<(&str, Value)> = vec![
        ("hew.ui.toast", json!({})),
        ("hew.ui.toast", json!({ "text": "" })),
        ("hew.ui.toast", json!({ "text": "x".repeat(201) })),
        ("hew.ui.toast", json!({ "text": "x", "kind": "loud" })),
        ("hew.ui.toast", json!({ "text": "x", "action": {} })),
        ("hew.ui.open", json!({})),
        ("hew.ui.open", json!({ "window": "Main" })),
        ("hew.ui.open", json!({ "window": "-a" })),
        ("hew.ui.open", json!({ "window": "main", "instance": "2" })),
        (
            "hew.ui.open",
            json!({ "window": "main", "params": "x".repeat(65_535) }),
        ),
        ("hew.ui.close", json!({ "window": "" })),
        ("hew.ui.close", json!([])),
        ("hew.ui.window.focus", json!({ "window": 1 })),
        (
            "hew.ui.window.set",
            json!({ "window": "main", "can_close": false }),
        ),
        (
            "hew.ui.window.set",
            json!({ "window": "main", "size": [0, 10] }),
        ),
        (
            "hew.ui.window.set",
            json!({ "window": "main", "size": [10, 4097] }),
        ),
        (
            "hew.ui.window.set",
            json!({ "window": "main", "size": [10.5, 10] }),
        ),
        (
            "hew.ui.window.set",
            json!({ "window": "main", "size": [10] }),
        ),
        (
            "hew.ui.window.set",
            json!({ "window": "main", "size": "big" }),
        ),
        (
            "hew.ui.window.set",
            json!({ "window": "main", "position": [1e9, 0] }),
        ),
        (
            "hew.ui.window.set",
            json!({ "window": "main", "title": "" }),
        ),
        ("hew.ui.ask", json!({ "title": "T" })),
        ("hew.ui.ask", json!({ "title": "", "fields": [] })),
        (
            "hew.ui.ask",
            json!({ "title": "T", "fields": vec![check.clone(); 17] }),
        ),
        (
            "hew.ui.ask",
            json!({ "title": "T", "fields": [check.clone(), check.clone()] }),
        ),
        (
            "hew.ui.ask",
            json!({ "title": "T", "fields": [], "buttons": ["OK"] }),
        ),
        ("hew.ui.ask", field(json!("a"))),
        (
            "hew.ui.ask",
            field(json!({ "id": "a", "kind": "material", "label": "A" })),
        ),
        ("hew.ui.ask", field(json!({ "id": "a", "kind": "check" }))),
        (
            "hew.ui.ask",
            field(json!({ "id": "A", "kind": "check", "label": "A" })),
        ),
        (
            "hew.ui.ask",
            field(json!({ "id": "a", "kind": "check", "label": "A", "min": 1 })),
        ),
        (
            "hew.ui.ask",
            field(json!({ "id": "a", "kind": "check", "label": "A", "default": "y" })),
        ),
        (
            "hew.ui.ask",
            field(json!({ "id": "a", "kind": "length", "label": "A", "default": "1m" })),
        ),
        (
            "hew.ui.ask",
            field(json!({ "id": "a", "kind": "number", "label": "A", "min": 2, "max": 1 })),
        ),
        (
            "hew.ui.ask",
            field(json!({ "id": "a", "kind": "number", "label": "A", "step": 0 })),
        ),
        (
            "hew.ui.ask",
            field(json!({ "id": "a", "kind": "number", "label": "A", "max": "9" })),
        ),
        (
            "hew.ui.ask",
            field(json!({ "id": "a", "kind": "select", "label": "A" })),
        ),
        (
            "hew.ui.ask",
            field(json!({ "id": "a", "kind": "select", "label": "A", "options": [] })),
        ),
        (
            "hew.ui.ask",
            field(json!({ "id": "a", "kind": "select", "label": "A", "options": ["x", "x"] })),
        ),
        (
            "hew.ui.ask",
            field(json!({ "id": "a", "kind": "select", "label": "A", "options": ["x", 1] })),
        ),
        (
            "hew.ui.ask",
            field(
                json!({ "id": "a", "kind": "select", "label": "A", "options": ["x"], "default": "y" }),
            ),
        ),
        ("hew.ui.open_url", json!({})),
        ("hew.ui.open_url", json!({ "url": "" })),
        ("hew.ui.open_url", json!({ "url": 1 })),
        (
            "hew.ui.open_url",
            json!({ "url": "https://a.example", "target": "_self" }),
        ),
    ];
    let registry = Registry::protocol_1();
    let (mut conn, mut doc) = session(&registry, Grant::app());
    for (method, params) in cases {
        let r = dispatch(&mut conn, &registry, &mut doc, method, params.clone());
        assert_eq!(
            r.error.as_ref().map(|e| e.code),
            Some(codes::INVALID_PARAMS),
            "{method} {params}: {r:?}"
        );
    }
}

/// The host checks `hew.ui.open_url`'s scheme, then its length, then the
/// person's activation, so the kernel judges neither of the first two: an
/// address it would fail on either still reaches the host's refusal.
#[cfg(hew_preview)]
#[test]
fn open_url_leaves_the_scheme_and_length_to_the_host() {
    let registry = Registry::protocol_1();
    let (mut conn, mut doc) = session(&registry, Grant::app());
    for url in [
        "file:///etc/passwd".to_string(),
        format!("https://a.example/{}", "x".repeat(10_000)),
    ] {
        let r = dispatch(
            &mut conn,
            &registry,
            &mut doc,
            "hew.ui.open_url",
            json!({ "url": url }),
        );
        assert_eq!(refusal_name(&r), Some("host_capability_missing"), "{r:?}");
    }
}
