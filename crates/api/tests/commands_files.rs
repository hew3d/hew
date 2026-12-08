//! `hew.files.*` and `hew.clipboard.*` at the dispatcher. Only the page's
//! plugin host performs these, for a running plugin's own connection: it
//! sends each frame to the kernel first and acts only when the kernel
//! answers `host_capability_missing`. So the same answer is what the live
//! socket, `hew-cli`, an MCP agent and a connected app get in a preview
//! build (once their params check out); production answers `preview_only`.
//! The bytes of a file, and the clipboard text a plugin writes, never ride
//! in a frame: they travel beside it from the SDK wrappers to the host.
//! Run in both configurations.

use api::preview::{self, PREVIEW_BUILD, PREVIEW_ONLY};
use api::registry::{CommandClass, permission_table};
use api::{
    Connection, DispatchOutcome, Grant, NoHost, Permission, Registry, Request, RequestId, Response,
    codes, schema_check,
};
use kernel::Document;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const FILES: &[&str] = &[
    "hew.files.save_target",
    "hew.files.write",
    "hew.files.open",
    "hew.files.view_pdf",
];
const CLIPBOARD: &[&str] = &["hew.clipboard.read_text", "hew.clipboard.write_text"];

fn names() -> impl Iterator<Item = &'static str> {
    FILES.iter().chain(CLIPBOARD).copied()
}

/// Each of the five commands with params that check out.
fn valid() -> Vec<(&'static str, Value)> {
    vec![
        (
            "hew.files.save_target",
            json!({ "suggested_name": "parts.csv", "formats": ["csv", "tsv-csv"] }),
        ),
        ("hew.files.write", json!({ "token": "save_1" })),
        (
            "hew.files.open",
            json!({ "formats": ["csv"], "multiple": true }),
        ),
        ("hew.files.view_pdf", json!({ "name": "plan.pdf" })),
        ("hew.clipboard.read_text", json!({})),
        ("hew.clipboard.write_text", json!({})),
    ]
}

fn set(permissions: &[Permission]) -> BTreeSet<Permission> {
    permissions.iter().cloned().collect()
}

/// Every kind of caller that holds the permissions: the socket, the CLI
/// and MCP, a plugin's frame the host did not answer, and a connected app.
fn callers() -> Vec<(&'static str, Grant)> {
    let held = || set(&[Permission::Files, Permission::Clipboard]);
    vec![
        ("live socket", Grant::app()),
        ("CLI and MCP", Grant::core()),
        (
            "plugin",
            Grant::plugin("com.example.files", Some("doc_1"), held()),
        ),
        ("connected app", Grant::connected_app("pair-1", held())),
    ]
}

fn reply(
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
    let mut conn = Connection::new(grant, "commands-files");
    for (method, params) in [
        ("hew.meta.hello", json!({ "protocol": 1 })),
        ("hew.doc.attach", json!({})),
    ] {
        let r = reply(&mut conn, registry, &mut doc, method, params);
        assert!(r.error.is_none(), "{method}: {:?}", r.error);
    }
    (conn, doc)
}

fn refusal_name(r: &Response) -> Option<&str> {
    let e = r.error.as_ref()?;
    (e.code == codes::REFUSED).then_some(())?;
    e.data.as_ref()?.get("refusal")?.as_str()
}

fn transact(
    conn: &mut Connection,
    registry: &Registry,
    doc: &mut Document,
    method: &str,
    params: Value,
) -> Response {
    reply(
        conn,
        registry,
        doc,
        "hew.doc.transact",
        json!({ "commands": [{ "method": method, "params": params }] }),
    )
}

// ------------------------------------------------- from outside the host

/// Neither a plain request nor a one-command transaction performs
/// anything from outside the plugin host. A forged token is not judged
/// here: the token table is the host's.
#[test]
fn a_files_or_clipboard_command_from_outside_the_plugin_host_is_refused() {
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
            let plain = reply(&mut conn, &registry, &mut doc, method, params.clone());
            assert_eq!(
                refusal_name(&plain),
                Some(expected),
                "{caller} {method}: {plain:?}"
            );
            let wrapped = transact(&mut conn, &registry, &mut doc, method, params);
            assert_eq!(
                refusal_name(&wrapped),
                Some(expected),
                "{caller} {method} in a transaction: {wrapped:?}"
            );
        }
        assert_eq!(doc.history_generation(), before, "{caller}");
    }
}

#[test]
fn all_five_are_gated_and_only_a_preview_build_serves_them() {
    let served = Registry::protocol_1();
    for name in names() {
        assert!(
            preview::feature_of_command(name).is_some(),
            "{name} is not in preview-features.json"
        );
        assert_eq!(served.get(name).is_some(), PREVIEW_BUILD, "{name}");
    }
}

// ------------------------------------------------------- the registry rows

/// Solitary, served by the host, no history step, and never a pure read
/// (each has an effect outside the document). The `Debug` text is checked
/// so the last holds for whatever flag a declaration carries.
#[test]
fn every_files_and_clipboard_command_is_a_solitary_host_effect() {
    let registry = Registry::reference();
    let declared: BTreeSet<&str> = registry
        .commands()
        .filter(|c| c.name.starts_with("hew.files.") || c.name.starts_with("hew.clipboard."))
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(declared, names().collect());
    for name in names() {
        let decl = registry.get(name).expect("declared");
        assert_eq!(decl.class, CommandClass::Solitary, "{name}");
        assert_eq!(decl.served, api::registry::Served::Host, "{name}");
        assert!(!decl.mutates_document, "{name}");
        assert!(decl.implemented, "{name}");
        assert!(
            !format!("{decl:?}").contains("pure_read: true"),
            "{name} is not a pure read"
        );
    }
}

/// `files` and `clipboard` each gate their own commands, and have a row of
/// their own in the permission table.
#[test]
fn each_command_needs_its_own_permission() {
    let registry = Registry::reference();
    for (list, permission) in [
        (FILES, Permission::Files),
        (CLIPBOARD, Permission::Clipboard),
    ] {
        for name in list {
            assert_eq!(
                registry.get(name).expect("declared").permission,
                permission,
                "{name}"
            );
        }
        let rows: BTreeSet<&str> = permission_table()
            .into_iter()
            .filter(|(_, p)| *p == permission)
            .map(|(n, _)| n)
            .collect();
        assert_eq!(rows, list.iter().copied().collect(), "{permission:?}");
    }
}

/// The whole refusal inventory of each command, the names the plugin host
/// answers included. None has `not_available_in_shop`: Shop's grant holds
/// neither permission, so the kernel answers "not permitted" there.
#[test]
fn each_command_declares_its_refusals() {
    let expected: BTreeMap<&str, Vec<&str>> = [
        (
            "hew.files.save_target",
            vec![
                "no_user_activation",
                "request_pending",
                "files_format_unknown",
                "files_extension_refused",
                "save_failed",
            ],
        ),
        (
            "hew.files.write",
            vec![
                "files_token_invalid",
                "files_extension_refused",
                "files_too_large",
                "files_quota_exceeded",
                "save_failed",
            ],
        ),
        (
            "hew.files.open",
            vec![
                "no_user_activation",
                "request_pending",
                "files_format_unknown",
                "files_extension_refused",
                "files_too_many",
                "files_too_large",
                "files_quota_exceeded",
                "files_read_failed",
            ],
        ),
        // The PDF hand-off (M5 D50, D54): the bytes ride beside the call like
        // a write's, and the host judges them before it shows anything.
        // `not_a_pdf` is the one new name; the rest exist already.
        (
            "hew.files.view_pdf",
            vec![
                "no_user_activation",
                "request_pending",
                "files_too_large",
                "files_quota_exceeded",
                "not_a_pdf",
                "save_failed",
            ],
        ),
        (
            "hew.clipboard.read_text",
            vec![
                "no_user_activation",
                "clipboard_too_large",
                "clipboard_unavailable",
            ],
        ),
        (
            "hew.clipboard.write_text",
            vec![
                "clipboard_too_large",
                "clipboard_unavailable",
                "files_quota_exceeded",
            ],
        ),
    ]
    .into_iter()
    .collect();
    let registry = Registry::reference();
    for (name, mut refusals) in expected {
        refusals.extend(["host_capability_missing", "dry_run_host_command"]);
        let decl = registry.get(name).expect("declared");
        let declared: BTreeSet<&str> = decl.refusals.iter().map(String::as_str).collect();
        assert_eq!(declared, refusals.into_iter().collect(), "{name}");
    }
}

/// A declaration has no field for a limit, so the summary states each one.
/// The two commands whose content is not in their params say that it
/// travels through the SDK.
#[test]
fn the_summaries_state_the_limits_and_how_the_content_travels() {
    let registry = Registry::reference();
    for (name, needles) in [
        ("hew.files.save_target", &["5 minutes"][..]),
        ("hew.files.write", &["64 MiB", "256 MiB", "SDK"][..]),
        (
            "hew.files.open",
            &["16 files", "64 MiB", "128 MiB", "256 MiB", "SDK"][..],
        ),
        (
            "hew.files.view_pdf",
            &["64 MiB", "SDK", "%PDF-", "right after"][..],
        ),
        ("hew.clipboard.read_text", &["1 MiB"][..]),
        ("hew.clipboard.write_text", &["1 MiB", "SDK"][..]),
    ] {
        let summary = &registry.get(name).expect("declared").summary;
        for needle in needles {
            assert!(summary.contains(needle), "{name} lacks {needle}: {summary}");
        }
    }
}

// ------------------------------------------------------------ the schemas

fn assert_schema(schema: &Value, what: &str, accepted: &[Value], refused: &[Value]) {
    for value in accepted {
        if let Err(why) = schema_check::check(schema, value) {
            panic!("{what} should accept {value}: {why}");
        }
    }
    for value in refused {
        assert!(
            schema_check::check(schema, value).is_err(),
            "{what} should refuse {value}"
        );
    }
}

fn ids(count: usize) -> Vec<String> {
    (0..count).map(|i| format!("f{i}")).collect()
}

#[test]
fn the_params_schemas() {
    let registry = Registry::reference();
    let params = |name: &str| registry.get(name).expect("declared").params_schema.clone();
    for (name, value) in valid() {
        assert_schema(&params(name), name, &[value], &[json!({ "extra": 1 })]);
    }
    assert_schema(
        &params("hew.files.save_target"),
        "save_target params",
        &[
            json!({ "suggested_name": "a", "formats": [] }),
            json!({ "suggested_name": "a", "formats": ids(8) }),
        ],
        &[
            json!({ "formats": ["csv"] }),
            json!({ "suggested_name": "a" }),
            json!({ "suggested_name": "a", "formats": ids(9) }),
            json!({ "suggested_name": "a",
                "formats": [{ "id": "csv", "label": "CSV", "extension": "csv" }] }),
        ],
    );
    assert_schema(
        &params("hew.files.write"),
        "write params",
        &[],
        &[
            json!({}),
            json!({ "token": 1 }),
            json!({ "token": "t", "bytes_base64": "" }),
        ],
    );
    assert_schema(
        &params("hew.files.open"),
        "open params",
        &[
            json!({ "formats": [] }),
            json!({ "formats": ids(plugin_manifest::MAX_FORMATS) }),
        ],
        &[
            json!({}),
            json!({ "formats": ids(plugin_manifest::MAX_FORMATS + 1) }),
            json!({ "formats": ["csv"], "accept": ["csv"] }),
            json!({ "formats": ["csv"], "multiple": "yes" }),
        ],
    );
    // The bytes travel beside the call, never in its params, and a plugin
    // names no path.
    assert_schema(
        &params("hew.files.view_pdf"),
        "view_pdf params",
        &[json!({ "name": "plan" }), json!({ "name": "a b.PDF" })],
        &[
            json!({}),
            json!({ "name": "" }),
            json!({ "name": 1 }),
            json!({ "name": "a.pdf", "bytes": "JVBERi0=" }),
            json!({ "name": "a.pdf", "bytes_base64": "JVBERi0=" }),
            json!({ "name": "a.pdf", "path": "/tmp/a.pdf" }),
            json!({ "name": "a.pdf", "url": "https://example.com/a.pdf" }),
        ],
    );
    for name in CLIPBOARD {
        assert_schema(&params(name), name, &[json!({})], &[json!({ "text": "a" })]);
    }
}

/// The results as they cross the bus. In `open`'s, `buffer` is the index
/// of the file's bytes among the buffers that travel beside the frame; the
/// SDK wrapper puts `bytes` in its place.
#[test]
fn the_result_schemas() {
    let registry = Registry::reference();
    let result = |name: &str| registry.get(name).expect("declared").result_schema.clone();
    let cancelled = json!({ "cancelled": true });

    assert_schema(
        &result("hew.files.save_target"),
        "save_target result",
        &[
            cancelled.clone(),
            json!({ "cancelled": false, "token": "t", "format_id": "csv" }),
        ],
        &[
            json!({}),
            json!({ "cancelled": false }),
            json!({ "cancelled": false, "token": "t" }),
            json!({ "cancelled": false, "format_id": "csv" }),
            json!({ "cancelled": false, "token": "t", "format_id": "csv", "path": "/tmp/a.csv" }),
        ],
    );
    assert_schema(
        &result("hew.files.write"),
        "write result",
        &[json!({ "saved": true })],
        &[
            json!({}),
            json!({ "saved": false }),
            json!({ "saved": true, "path": "/tmp/a.csv" }),
        ],
    );
    let file = json!({ "name": "a.csv", "format_id": "csv", "buffer": 0 });
    assert_schema(
        &result("hew.files.open"),
        "open result",
        &[
            cancelled,
            json!({ "cancelled": false, "files": [file.clone()] }),
        ],
        &[
            json!({}),
            json!({ "cancelled": false }),
            json!({ "cancelled": false, "files": [{ "name": "a.csv", "buffer": 0 }] }),
            json!({ "cancelled": false, "files": [{ "name": "a.csv", "format_id": "csv" }] }),
            json!({ "cancelled": false,
                "files": [{ "name": "a.csv", "format_id": "csv", "buffer": 0, "path": "/tmp" }] }),
            json!({ "cancelled": false, "files": vec![file; 17] }),
        ],
    );
    // Never a path, never a viewer handle: the person's viewer opened it.
    assert_schema(
        &result("hew.files.view_pdf"),
        "view_pdf result",
        &[json!({}), json!({ "cancelled": true })],
        &[
            json!({ "cancelled": false }),
            json!({ "opened": true }),
            json!({ "path": "/tmp/a.pdf" }),
            json!({ "cancelled": true, "path": "/tmp/a.pdf" }),
        ],
    );
    assert_schema(
        &result("hew.clipboard.read_text"),
        "read_text result",
        &[json!({ "text": "" }), json!({ "text": "a\tb" })],
        &[
            json!({}),
            json!({ "text": 1 }),
            json!({ "text": "", "html": "" }),
        ],
    );
    assert_schema(
        &result("hew.clipboard.write_text"),
        "write_text result",
        &[json!({})],
        &[json!({ "written": true })],
    );
}

// --------------------------------------- what only a preview build reaches

#[cfg(hew_preview)]
#[test]
fn bad_files_and_clipboard_params_are_invalid_params() {
    let save = |formats: Value| json!({ "suggested_name": "a.csv", "formats": formats });
    let cases: Vec<(&str, Value)> = vec![
        ("hew.files.save_target", json!({})),
        ("hew.files.save_target", json!([])),
        ("hew.files.save_target", json!({ "formats": ["csv"] })),
        ("hew.files.save_target", json!({ "suggested_name": "a" })),
        (
            "hew.files.save_target",
            json!({ "suggested_name": "", "formats": ["csv"] }),
        ),
        (
            "hew.files.save_target",
            json!({ "suggested_name": 1, "formats": ["csv"] }),
        ),
        ("hew.files.save_target", save(json!("csv"))),
        ("hew.files.save_target", save(json!(ids(9)))),
        ("hew.files.save_target", save(json!([1]))),
        ("hew.files.save_target", save(json!([""]))),
        ("hew.files.save_target", save(json!(["CSV"]))),
        ("hew.files.save_target", save(json!([".csv"]))),
        ("hew.files.save_target", save(json!(["a".repeat(65)]))),
        // Formats are named by their manifest id, never described.
        (
            "hew.files.save_target",
            save(json!([{ "id": "csv", "label": "CSV", "extension": "csv" }])),
        ),
        (
            "hew.files.save_target",
            json!({ "suggested_name": "a", "formats": ["csv"], "path": "/tmp/a.csv" }),
        ),
        ("hew.files.write", json!({})),
        ("hew.files.write", json!({ "token": "" })),
        ("hew.files.write", json!({ "token": 1 })),
        ("hew.files.write", json!({ "token": "t", "text": "a" })),
        (
            "hew.files.write",
            json!({ "token": "t", "bytes_base64": "YQ==" }),
        ),
        (
            "hew.files.write",
            json!({ "token": "t", "path": "/tmp/a.csv" }),
        ),
        ("hew.files.view_pdf", json!({})),
        ("hew.files.view_pdf", json!({ "name": "" })),
        ("hew.files.view_pdf", json!({ "name": 1 })),
        // The bytes travel beside the frame, never in it.
        (
            "hew.files.view_pdf",
            json!({ "name": "a.pdf", "bytes": "JVBERi0=" }),
        ),
        (
            "hew.files.view_pdf",
            json!({ "name": "a.pdf", "path": "/tmp/a.pdf" }),
        ),
        ("hew.files.open", json!({})),
        ("hew.files.open", json!({ "formats": "csv" })),
        (
            "hew.files.open",
            json!({ "formats": ids(plugin_manifest::MAX_FORMATS + 1) }),
        ),
        ("hew.files.open", json!({ "formats": ["*"] })),
        (
            "hew.files.open",
            json!({ "formats": ["csv"], "multiple": 1 }),
        ),
        (
            "hew.files.open",
            json!({ "formats": ["csv"], "accept": ["csv"] }),
        ),
        ("hew.clipboard.read_text", json!({ "html": true })),
        ("hew.clipboard.read_text", json!([])),
        // The text travels beside the frame, never in it.
        ("hew.clipboard.write_text", json!({ "text": "a" })),
        ("hew.clipboard.write_text", json!("a")),
    ];
    let registry = Registry::protocol_1();
    let (mut conn, mut doc) = session(&registry, Grant::app());
    for (method, params) in cases {
        let r = reply(&mut conn, &registry, &mut doc, method, params.clone());
        assert_eq!(
            r.error.as_ref().map(|e| e.code),
            Some(codes::INVALID_PARAMS),
            "{method} {params}: {r:?}"
        );
    }
}

/// What only the host can judge reaches the host's refusal: whether the
/// manifest declares a format (and an empty list names none,
/// `files_format_unknown`), what a suggested name is cleaned to, and
/// whether a token is real.
#[cfg(hew_preview)]
#[test]
fn names_formats_and_tokens_are_left_to_the_host() {
    let registry = Registry::protocol_1();
    let (mut conn, mut doc) = session(&registry, Grant::app());
    for (method, params) in [
        (
            "hew.files.save_target",
            json!({ "suggested_name": "../../run.sh", "formats": ["not-declared"] }),
        ),
        (
            "hew.files.save_target",
            json!({ "suggested_name": "x".repeat(1_000), "formats": [] }),
        ),
        (
            "hew.files.save_target",
            json!({ "suggested_name": "CON", "formats": ids(8) }),
        ),
        ("hew.files.write", json!({ "token": "forged" })),
        ("hew.files.open", json!({ "formats": [] })),
        (
            "hew.files.open",
            json!({ "formats": ids(plugin_manifest::MAX_FORMATS), "multiple": false }),
        ),
        ("hew.files.open", json!({ "formats": ["a".repeat(64)] })),
    ] {
        let r = reply(&mut conn, &registry, &mut doc, method, params.clone());
        assert_eq!(
            refusal_name(&r),
            Some("host_capability_missing"),
            "{method} {params}: {r:?}"
        );
    }
}

/// A plugin without the permission is told so by the grant, so the host,
/// which acts only on `host_capability_missing`, does nothing. A plugin
/// that may only look at the model, as every plugin in Shop may at most,
/// reaches none of the five, and one permission does not stand for the
/// other.
#[cfg(hew_preview)]
#[test]
fn a_plugin_without_the_permission_is_not_permitted() {
    let viewer = [Permission::ModelRead, Permission::View];
    let registry = Registry::protocol_1();
    for (held, allowed) in [
        (set(&viewer), &[][..]),
        (
            set(&[Permission::ModelWrite, Permission::DocumentsSave]),
            &[][..],
        ),
        (set(&[Permission::Files]), FILES),
        (set(&[Permission::Clipboard]), CLIPBOARD),
    ] {
        let grant = Grant::plugin("com.example.files", Some("doc_1"), held.clone());
        let (mut conn, mut doc) = session(&registry, grant);
        for (method, params) in valid() {
            let plain = reply(&mut conn, &registry, &mut doc, method, params.clone());
            let wrapped = transact(&mut conn, &registry, &mut doc, method, params);
            for r in [plain, wrapped] {
                if allowed.contains(&method) {
                    assert_eq!(
                        refusal_name(&r),
                        Some("host_capability_missing"),
                        "{held:?} {method}: {r:?}"
                    );
                } else {
                    assert_eq!(
                        r.error.as_ref().map(|e| e.code),
                        Some(codes::NOT_PERMITTED),
                        "{held:?} {method}: {r:?}"
                    );
                }
            }
        }
    }
}

/// A host effect cannot be rehearsed.
#[cfg(hew_preview)]
#[test]
fn a_dry_run_refuses_each_command() {
    let registry = Registry::protocol_1();
    let (mut conn, mut doc) = session(&registry, Grant::app());
    for (method, params) in valid() {
        let r = reply(
            &mut conn,
            &registry,
            &mut doc,
            "hew.doc.transact",
            json!({ "commands": [{ "method": method, "params": params }], "dry_run": true }),
        );
        assert_eq!(
            refusal_name(&r),
            Some("dry_run_host_command"),
            "{method}: {r:?}"
        );
    }
}
