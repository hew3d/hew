//! What the desktop shell relies on from `hew.doc.transact`.
//!
//! The shell answers some commands itself and does not depend on this
//! crate (`shells/tauri/src-tauri/src/live_router.rs`). Two things here
//! keep it in step with the dispatcher:
//!
//! - It checks a client's `expect_generation` by sending an envelope with
//!   no commands and reading the refusal.
//! - It holds a private copy of the envelope members, pinned to
//!   [`api::transact::TxParams`] by the fixture list below.

use api::transact::{self, TxError, TxParams};
use api::{Connection, DispatchOutcome, Grant, NoHost, Request, RequestId};
use kernel::Document;
use serde_json::{Value, json};

static REGISTRY: std::sync::LazyLock<api::Registry> =
    std::sync::LazyLock::new(api::Registry::protocol_1);

fn send(conn: &mut Connection, doc: &mut Document, method: &str, params: Value) -> Value {
    let request = Request {
        document: None,
        jsonrpc: "2.0".into(),
        id: Some(RequestId::Number(7)),
        method: method.to_string(),
        params: Some(params),
    };
    match conn.dispatch(&REGISTRY, doc, &mut NoHost, request) {
        DispatchOutcome::Reply(r) => serde_json::to_value(r).unwrap(),
        other => panic!("{method}: {other:?}"),
    }
}

fn connection(grant: Grant, doc: &mut Document, attached: bool) -> Connection {
    let mut conn = Connection::new(grant, "probe");
    let r = send(&mut conn, doc, "hew.meta.hello", json!({ "protocol": 1 }));
    assert!(r.get("error").is_none(), "{r}");
    if attached {
        let r = send(&mut conn, doc, "hew.doc.attach", json!({}));
        assert!(r.get("error").is_none(), "{r}");
    }
    conn
}

/// An envelope with no commands answers by its `expect_generation` first
/// (`generation_moved` when stale), then by attachment (`-32002`), then as
/// malformed (`-32602`). Nothing runs in any case. This holds whatever the
/// grant, inside a read scope, and while a compound is open.
#[test]
fn an_empty_transaction_checks_the_generation_before_anything_else() {
    for restricted in [false, true] {
        for attached in [true, false] {
            for read_scope in [false, true] {
                for compound in [false, true] {
                    let case = format!(
                        "restricted {restricted}, attached {attached}, read scope {read_scope}, compound {compound}"
                    );
                    let grant = if restricted {
                        Grant::plugin("com.example.probe", None, Default::default())
                    } else {
                        Grant::core()
                    };
                    let mut doc = Document::new();
                    // Move the generation off zero.
                    let mut writer = connection(Grant::core(), &mut doc, true);
                    let r = send(
                        &mut writer,
                        &mut doc,
                        "hew.guide.point",
                        json!({ "position": [0.0, 0.0, 0.0] }),
                    );
                    assert!(r.get("error").is_none(), "{r}");
                    let mut conn = connection(grant, &mut doc, attached);
                    if read_scope {
                        conn.begin_read_scope();
                    }
                    let token = compound.then(|| {
                        doc.begin_compound(kernel::CompoundMeta {
                            label: "Parts".into(),
                            origin: kernel::HistoryOrigin::Connection(
                                "plugin:com.example.p".into(),
                            ),
                            coalesce: None,
                        })
                    });
                    let generation = doc.history_generation();
                    assert_ne!(generation, 0, "{case}");
                    let epoch = doc.document_epoch();
                    let depth = doc.undo_depth();

                    let stale = generation + 5;
                    let r = send(
                        &mut conn,
                        &mut doc,
                        "hew.doc.transact",
                        json!({ "expect_generation": stale, "commands": [] }),
                    );
                    assert_eq!(r["error"]["code"], -32000, "{case}: {r}");
                    let data = &r["error"]["data"];
                    assert_eq!(data["refusal"], "generation_moved", "{case}: {r}");
                    assert_eq!(data["failed_method"], "hew.doc.transact", "{case}: {r}");
                    assert_eq!(data["failed_index"], 0, "{case}: {r}");
                    assert_eq!(
                        data["detail"],
                        json!({ "expected": stale, "actual": generation }),
                        "{case}: {r}"
                    );
                    // The text the desktop window repeats when it refuses
                    // an operation for the same reason.
                    assert_eq!(
                        data["explanation"],
                        "The document changed since this envelope was computed. Read it again and resend.",
                        "{case}: {r}"
                    );

                    let r = send(
                        &mut conn,
                        &mut doc,
                        "hew.doc.transact",
                        json!({ "expect_generation": generation, "commands": [] }),
                    );
                    let code = if attached { -32602 } else { -32002 };
                    assert_eq!(r["error"]["code"], code, "{case}: {r}");

                    assert_eq!(doc.history_generation(), generation, "{case}");
                    assert_eq!(doc.document_epoch(), epoch, "{case}");
                    assert_eq!(doc.undo_depth(), depth, "{case}");
                    assert_eq!(doc.compound_depth() > 0, compound, "{case}");
                    if let Some(token) = token {
                        doc.abort_compound(token).unwrap();
                    }
                }
            }
        }
    }
}

/// The envelope members, as JSON text, and whether the dispatcher accepts
/// them (it parses into [`TxParams`] and `precheck` does not call them
/// invalid). `shells/tauri/src-tauri/src/live_router.rs` holds the same
/// list for its private copy of the parse: change both together.
const TX_ENVELOPE_FIXTURES: &[(&str, bool)] = &[
    (r#"{"commands":[{"method":"hew.doc.focus"}]}"#, true),
    (
        r#"{"commands":[{"method":"hew.doc.focus","params":{}}]}"#,
        true,
    ),
    (
        r#"{"commands":[{"method":"hew.doc.focus","params":null}]}"#,
        true,
    ),
    (
        r#"{"commands":[{"method":"hew.doc.focus","as":"a"}]}"#,
        true,
    ),
    (
        r#"{"commands":[{"method":"hew.doc.focus","as":null}]}"#,
        true,
    ),
    (
        r#"{"commands":[{"method":"hew.doc.focus","extra":1}]}"#,
        true,
    ),
    (
        r#"{"extra":1,"commands":[{"method":"hew.doc.focus"}]}"#,
        true,
    ),
    (
        r#"{"label":null,"commands":[{"method":"hew.doc.focus"}]}"#,
        true,
    ),
    (
        r#"{"label":"","commands":[{"method":"hew.doc.focus"}]}"#,
        true,
    ),
    (
        r#"{"label":"Save it","commands":[{"method":"hew.doc.focus"}]}"#,
        true,
    ),
    (
        r#"{"expect_generation":null,"commands":[{"method":"hew.doc.focus"}]}"#,
        true,
    ),
    (
        r#"{"expect_generation":0,"commands":[{"method":"hew.doc.focus"}]}"#,
        true,
    ),
    (
        r#"{"expect_generation":18446744073709551615,"commands":[{"method":"hew.doc.focus"}]}"#,
        true,
    ),
    (
        r#"{"coalesce":null,"commands":[{"method":"hew.doc.focus"}]}"#,
        true,
    ),
    (
        r#"{"coalesce":"k","commands":[{"method":"hew.doc.focus"}]}"#,
        true,
    ),
    // 64 bytes, in ASCII and in two-byte characters.
    (
        r#"{"coalesce":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","commands":[{"method":"hew.doc.focus"}]}"#,
        true,
    ),
    (
        r#"{"coalesce":"éééééééééééééééééééééééééééééééé","commands":[{"method":"hew.doc.focus"}]}"#,
        true,
    ),
    (
        r#"{"dry_run":false,"commands":[{"method":"hew.doc.focus"}]}"#,
        true,
    ),
    (
        r#"{"label":5,"commands":[{"method":"hew.doc.focus"}]}"#,
        false,
    ),
    (
        r#"{"label":false,"commands":[{"method":"hew.doc.focus"}]}"#,
        false,
    ),
    (
        r#"{"label":[],"commands":[{"method":"hew.doc.focus"}]}"#,
        false,
    ),
    (r#"{"commands":[{"method":"hew.doc.focus","as":3}]}"#, false),
    (
        r#"{"commands":[{"method":"hew.doc.focus","as":{}}]}"#,
        false,
    ),
    (
        r#"{"expect_generation":-1,"commands":[{"method":"hew.doc.focus"}]}"#,
        false,
    ),
    (
        r#"{"expect_generation":1.5,"commands":[{"method":"hew.doc.focus"}]}"#,
        false,
    ),
    (
        r#"{"expect_generation":7.0,"commands":[{"method":"hew.doc.focus"}]}"#,
        false,
    ),
    (
        r#"{"expect_generation":"7","commands":[{"method":"hew.doc.focus"}]}"#,
        false,
    ),
    (
        r#"{"expect_generation":true,"commands":[{"method":"hew.doc.focus"}]}"#,
        false,
    ),
    (
        r#"{"expect_generation":18446744073709551616,"commands":[{"method":"hew.doc.focus"}]}"#,
        false,
    ),
    (
        r#"{"coalesce":"","commands":[{"method":"hew.doc.focus"}]}"#,
        false,
    ),
    (
        r#"{"coalesce":5,"commands":[{"method":"hew.doc.focus"}]}"#,
        false,
    ),
    // 65 bytes in ASCII, and 66 in 33 two-byte characters.
    (
        r#"{"coalesce":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","commands":[{"method":"hew.doc.focus"}]}"#,
        false,
    ),
    (
        r#"{"coalesce":"ééééééééééééééééééééééééééééééééé","commands":[{"method":"hew.doc.focus"}]}"#,
        false,
    ),
    (
        r#"{"dry_run":null,"commands":[{"method":"hew.doc.focus"}]}"#,
        false,
    ),
];

#[test]
fn the_shells_envelope_fixtures_are_the_dispatchers_own_verdicts() {
    let doc = Document::new();
    for (text, accepted) in TX_ENVELOPE_FIXTURES {
        let value: Value = serde_json::from_str(text).expect(text);
        let dispatcher = serde_json::from_value::<TxParams>(value)
            .is_ok_and(|tx| !matches!(transact::precheck(&doc, &tx), Err(TxError::Invalid(_))));
        assert_eq!(dispatcher, *accepted, "{text}");
    }
}
