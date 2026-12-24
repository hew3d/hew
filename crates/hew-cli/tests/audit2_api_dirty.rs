//! Audit reproduction: the headless host's `dirty` flag.

use api::{Connection, DispatchOutcome, Grant, Request, RequestId};
use hew_cli::host::CliHost;
use kernel::Document;
use serde_json::{Value, json};

fn call(
    conn: &mut Connection,
    registry: &api::Registry,
    doc: &mut Document,
    host: &mut CliHost,
    method: &str,
    params: Value,
) -> Value {
    let request = Request {
        document: None,
        jsonrpc: "2.0".into(),
        id: Some(RequestId::Number(1)),
        method: method.into(),
        params: Some(params),
    };
    let DispatchOutcome::Reply(r) = conn.dispatch(registry, doc, host, request) else {
        panic!("{method} replies")
    };
    assert!(r.error.is_none(), "{method}: {:?}", r.error);
    r.result.unwrap_or(Value::Null)
}

/// Finding C-19: a change the save would write, but that has no undo entry,
/// still marks the document as needing a save.
#[test]
fn adding_a_scene_makes_the_headless_document_dirty() {
    let registry = api::Registry::protocol_1();
    let mut conn = Connection::new(Grant::core(), "audit").with_strict_refusals();
    let mut doc = Document::new();
    let mut host = CliHost::new();
    for (m, p) in [
        ("hew.meta.hello", json!({ "protocol": 1 })),
        ("hew.doc.attach", json!({})),
        ("hew.scenes.add", json!({})),
    ] {
        call(&mut conn, &registry, &mut doc, &mut host, m, p);
    }
    let docs = call(
        &mut conn,
        &registry,
        &mut doc,
        &mut host,
        "hew.meta.documents",
        json!({}),
    );
    assert!(
        docs.to_string().contains("\"dirty\":true"),
        "a Scene was added and the document reports clean: {docs}"
    );
}
