//! Multi-document routing for `--live` (docs/agents/HEW_API.md §4.2, §11.2).
//!
//! The socket transport in `live.rs` used to bind every connection to ONE
//! window at accept time, so an automation could only ever reach whichever
//! document happened to be front-most when it connected. This module is
//! the routing layer between that transport and the per-window webviews
//! (each of which owns exactly one document and one `api::Connection` per
//! client — `crates/wasm-api/src/live.rs`):
//!
//! - It keeps a registry of the open documents with host-lifetime-unique
//!   ids (`doc_N`, never reused: window labels are never reused, so an id
//!   outlives its window and a stale one can never name a different
//!   document).
//! - It answers the host-wide commands no single webview can: the
//!   document list (`hew.meta.documents`, and the `documents` of the
//!   `hello` reply), `hew.doc.attach` to a named document, and the window
//!   lifecycle (`hew.doc.new`/`open` into a NEW window, `close`, `focus`).
//! - It routes every other frame to the connection's current window — or,
//!   when the frame carries a top-level `"document"` member, to that
//!   document for just that one request.
//!
//! A client connection therefore holds one wasm-side session per window it
//! has touched. A session is opened lazily the first time the connection
//! addresses a window: the shell replays the client's own `hello` into it
//! (the webview's `api::Connection` needs one), then attaches. Nothing in
//! this path raises, focuses, or otherwise disturbs a window: delivery is
//! `emit_to(label)`, which reaches a background window exactly as it
//! reaches the front one.
//!
//! The pure halves — frame classification, reply shaping, the document
//! list — are free functions with unit tests; the stateful half needs a
//! live `AppHandle`.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use crate::live::{ConnPayload, FramePayload, LiveApi, ReplyEvent, REPLY_TIMEOUT};
use crate::live_wait::{
    await_reply, error_code, probe_hello, ready_timeout, Pace, SendError, NOT_READY, PROBE_ID,
    PROBE_TIMEOUT,
};

// `crates/api/src/envelope.rs`'s `codes`, mirrored (this crate is its own
// workspace and has no `api` dependency, only raw JSON-RPC text).
const REFUSED: i64 = -32000;
const INVALID_PARAMS: i64 = -32602;
const NO_DOCUMENT: i64 = -32002;
const INTERNAL_FAULT: i64 = -32003;

/// How long `hew.doc.open` waits for a file to load and `hew.doc.close`
/// for the window's decision (a save prompt cannot happen here — `discard`
/// or a refusal — but a large document's teardown takes a moment).
const OP_TIMEOUT: Duration = Duration::from_secs(120);

/// How long a window gets to answer `hew.doc.close` — the question is "any
/// unsaved work?", answered from memory, so silence for this long means a hung page.
const CLOSE_ANSWER_TIMEOUT: Duration = Duration::from_secs(30);

/// How long an attach to an already-open window waits for that window's
/// `load_notes`: answered from memory, so a short wait; past it the attach
/// reports what the shell last heard (see [`attach_load_notes`]).
const LOAD_NOTES_TIMEOUT: Duration = Duration::from_millis(2500);

// ------------------------------------------------------------- shared state

/// What the shell knows about each document window beyond what Tauri
/// reports. Session-only; nothing here is persisted.
#[derive(Default)]
pub(crate) struct DocState {
    next_id: u32,
    /// window label → `doc_N`.
    ids: HashMap<String, String>,
    /// window label → the client-chosen label from `hew.doc.new`/`open`.
    labels: HashMap<String, String>,
    /// window label → `hew.doc.open`'s `load_notes` from the `open` the
    /// shell ran in that window, the fallback when an attach cannot ask.
    load_notes: HashMap<String, Value>,
    /// window label → unsaved changes, as last reported by the webview
    /// (`set_document_dirty`).
    dirty: HashMap<String, bool>,
    /// window label → the document's persistent id (`document_id`,
    /// HEW_FILE_FORMAT.md §2), as last reported by the webview
    /// (`set_document_id`) after an open or a save; absent = none yet.
    document_ids: HashMap<String, String>,
}

impl DocState {
    /// The id for `label`, minted on first sight.
    pub(crate) fn id_for(&mut self, label: &str) -> String {
        if let Some(id) = self.ids.get(label) {
            return id.clone();
        }
        self.next_id += 1;
        let id = format!("doc_{}", self.next_id);
        self.ids.insert(label.to_string(), id.clone());
        id
    }

    pub(crate) fn set_dirty(&mut self, label: &str, dirty: bool) {
        self.dirty.insert(label.to_string(), dirty);
    }

    /// Whether window `label` last reported unsaved changes (false when it
    /// never reported). The update restart asks these windows first.
    #[cfg_attr(not(hew_updater), allow(dead_code))]
    pub(crate) fn is_dirty(&self, label: &str) -> bool {
        self.dirty.get(label).copied().unwrap_or(false)
    }

    /// Records (or, with `None`, clears) the persistent id of window
    /// `label`'s document.
    pub(crate) fn set_document_id(&mut self, label: &str, id: Option<String>) {
        match id {
            Some(id) => {
                self.document_ids.insert(label.to_string(), id);
            }
            None => {
                self.document_ids.remove(label);
            }
        }
    }
}

/// `hew://document-id`'s payload: the id this shell gave a window's
/// document, which every event that window emits names
/// (docs/agents/HEW_API.md §4.5).
#[derive(Clone, serde::Serialize)]
pub(crate) struct DocumentIdPayload {
    pub(crate) id: String,
}

/// Tells document window `label` its document's id (minting it if this is
/// the first time anything asked). The window calls `frontend_ready` once
/// its listeners are up, which is when this runs.
pub(crate) fn emit_document_id(app: &AppHandle, label: &str) {
    let Some(state) = app.try_state::<LiveApi>() else {
        return;
    };
    let id = state.docs.lock().expect("docs mutex").id_for(label);
    let _ = app.emit_to(label, "hew://document-id", DocumentIdPayload { id });
}

/// One window as the pure document-list builder sees it.
pub(crate) struct WindowFacts {
    pub label: String,
    pub title: String,
    pub path: Option<String>,
}

/// Builds the `hew.meta.documents` entries, in window creation order. Pure:
/// `front` is the user's front-most document window, `attached` this
/// connection's current one.
pub(crate) fn build_documents(
    state: &mut DocState,
    windows: &[WindowFacts],
    front: Option<&str>,
    attached: Option<&str>,
) -> Vec<Value> {
    windows
        .iter()
        .map(|w| {
            let mut entry = json!({
                "id": state.id_for(&w.label),
                "title": w.title,
                "path": w.path,
                "dirty": state.dirty.get(&w.label).copied().unwrap_or(false),
                "document_id": state.document_ids.get(&w.label),
                "front": front == Some(w.label.as_str()),
                "attached": attached == Some(w.label.as_str()),
            });
            if let Some(label) = state.labels.get(&w.label) {
                entry["label"] = Value::String(label.clone());
            }
            entry
        })
        .collect()
}

// -------------------------------------------------------- frame classification

/// The commands the shell answers itself rather than forwarding.
const HOST_METHODS: &[&str] = &[
    "hew.doc.save",
    "hew.doc.revert",
    "hew.meta.documents",
    "hew.doc.attach",
    "hew.doc.new",
    "hew.doc.open",
    "hew.doc.close",
    "hew.doc.focus",
];

/// The plugin commands the shell answers itself. None completes anything
/// that manages a plugin: `hew.plugin.list`, `hew.plugin.activity` and
/// `hew.plugin.console` read, `hew.plugin.dev` only asks the page to show a
/// request (`plugins::plugins::bus_dev`), and `hew.plugin.reload` only asks
/// the hosts to reload a developer-folder plugin that is running
/// (`plugins::plugin_data::bus_reload`).
const PLUGIN_HOST_METHODS: &[&str] = &[
    "hew.plugin.list",
    "hew.plugin.dev",
    "hew.plugin.activity",
    "hew.plugin.console",
    "hew.plugin.reload",
];

/// The envelope members the dispatcher's `api::Request` declares. Its
/// derived parse refuses a frame that repeats any of them; a parse into a
/// `Value` keeps the last one instead, so the two would read such a frame
/// differently.
const ENVELOPE_MEMBERS: [&str; 5] = ["jsonrpc", "id", "method", "params", "document"];

/// Whether `line` is a JSON object that repeats one of the
/// [`ENVELOPE_MEMBERS`] at its top level. Anything else (not JSON, not an
/// object, repeats only of other members) is `false`.
pub(crate) fn repeats_an_envelope_member(line: &str) -> bool {
    use serde::de::{Deserializer, IgnoredAny, MapAccess, Visitor};

    struct Repeats;
    impl<'de> Visitor<'de> for Repeats {
        type Value = bool;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a JSON-RPC frame")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<bool, A::Error> {
            // Read to the end: the deserializer checks the object closes.
            let mut seen = [false; ENVELOPE_MEMBERS.len()];
            let mut repeats = false;
            while let Some(key) = map.next_key::<std::borrow::Cow<'de, str>>()? {
                map.next_value::<IgnoredAny>()?;
                if let Some(i) = ENVELOPE_MEMBERS.iter().position(|m| *m == key) {
                    repeats |= seen[i];
                    seen[i] = true;
                }
            }
            Ok(repeats)
        }
    }
    let mut de = serde_json::Deserializer::from_str(line);
    de.deserialize_map(Repeats).unwrap_or(false)
}

/// What to do with one client frame.
#[derive(Debug, PartialEq)]
pub(crate) enum Routed {
    /// A notification for a shell-answered command: nothing to run, no
    /// reply (§4.1).
    Drop,
    /// A shell-answered command. `wrapped` is true when it arrived as the
    /// sole command of a `hew.doc.transact` envelope — the canonical MCP
    /// invocation of a solitary command (§6.4, §13) — and so is answered
    /// in the transaction result shape.
    ///
    /// `label` and `expect_generation` are the envelope's own members (a
    /// bare command has none): the reply echoes the one, and the other is
    /// checked against the target document before anything runs.
    Host {
        id: Value,
        method: &'static str,
        params: Value,
        wrapped: bool,
        label: Option<String>,
        expect_generation: Option<u64>,
    },
    /// Everything else: forward to a webview. `line` has the envelope's
    /// `document` member removed; `document` is that member, the target
    /// for this one request. `is_hello` marks the reply as one whose
    /// `documents` the shell fills in. `method` is the frame's top-level
    /// method (`""` when it has none), which a refusal the shell answers
    /// for the forward names.
    Forward {
        line: String,
        document: Option<String>,
        needs_reply: bool,
        is_hello: bool,
        method: String,
    },
}

/// `crates/api`'s `transact::TxParams`, mirrored: the same members, types
/// and serde attributes, so the shell answers exactly the envelopes the
/// dispatcher accepts and forwards the rest for the dispatcher's own
/// refusal. The fixture list in the tests here and in
/// `crates/api/tests/transact_envelope.rs` keeps the two in step.
#[derive(serde::Deserialize)]
struct TxParamsMirror {
    #[serde(default)]
    label: Option<String>,
    commands: Vec<TxCommandMirror>,
    #[serde(default)]
    expect_generation: Option<u64>,
    #[serde(default)]
    coalesce: Option<String>,
    #[serde(rename = "dry_run", default)]
    _dry_run: bool,
}

/// `crates/api`'s `transact::TxCommand`, mirrored (see [`TxParamsMirror`]).
#[derive(serde::Deserialize)]
struct TxCommandMirror {
    #[serde(rename = "method")]
    _method: String,
    #[serde(rename = "as", default)]
    _label: Option<String>,
    #[serde(default)]
    params: Option<Value>,
}

/// The envelope `params` as the dispatcher reads them, or `None` when the
/// dispatcher refuses them: they do not parse as `TxParams`, or `coalesce`
/// is outside `transact::precheck`'s 1..=64 bytes.
fn parse_envelope(params: &Value) -> Option<TxParamsMirror> {
    let tx = serde_json::from_value::<TxParamsMirror>(params.clone()).ok()?;
    if tx
        .coalesce
        .as_ref()
        .is_some_and(|key| key.is_empty() || key.len() > 64)
    {
        return None;
    }
    Some(tx)
}

/// The top-level `method` of `line`, `""` when it has none.
fn frame_method(line: &str) -> String {
    serde_json::from_str::<Value>(line)
        .ok()
        .and_then(|v| v.get("method").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_default()
}

/// Classifies `line`. An unparseable frame is forwarded untouched — the
/// webview's dispatcher answers it with its own parse error.
pub(crate) fn classify(line: &str) -> Routed {
    classify_skipping(line, None)
}

/// [`classify`], treating `skip` (a method the shell would normally answer)
/// as an ordinary forwarded command.
fn classify_skipping(line: &str, skip: Option<&str>) -> Routed {
    let host_methods: Vec<&'static str> = HOST_METHODS
        .iter()
        .chain(PLUGIN_HOST_METHODS)
        .copied()
        .filter(|m| Some(*m) != skip)
        .collect();
    // A frame that repeats an envelope member is the dispatcher's to
    // refuse (its parse error), never the shell's to read last-wins and
    // answer: forwarded byte for byte, `document` and all.
    if repeats_an_envelope_member(line) {
        return Routed::Forward {
            line: line.to_string(),
            document: None,
            needs_reply: true,
            is_hello: false,
            method: frame_method(line),
        };
    }
    let Ok(mut value) = serde_json::from_str::<Value>(line) else {
        return Routed::Forward {
            line: line.to_string(),
            document: None,
            needs_reply: true,
            is_hello: false,
            method: String::new(),
        };
    };
    // `id: null` is a notification, same rule as the dispatcher's.
    let id = value.get("id").filter(|id| !id.is_null()).cloned();
    let method = value
        .get("method")
        .and_then(Value::as_str)
        .map(str::to_string);
    let params = value.get("params").cloned().unwrap_or_else(|| json!({}));
    // The envelope's `document` addresses this one request (§4.2). For the
    // commands that take a target it is that command's default — an
    // explicit `params.document` wins — so `hew.doc.close` addressed by
    // envelope closes THAT document, never the connection's current one.
    let envelope_document = value
        .get("document")
        .and_then(Value::as_str)
        .map(str::to_string);
    let with_envelope = |method: &str, mut params: Value| -> Value {
        if matches!(
            method,
            "hew.doc.attach"
                | "hew.doc.close"
                | "hew.doc.focus"
                | "hew.doc.save"
                | "hew.doc.revert"
        ) {
            if let (Some(doc), Some(object)) = (&envelope_document, params.as_object_mut()) {
                object
                    .entry("document")
                    .or_insert_with(|| Value::String(doc.clone()));
            }
        }
        params
    };

    if let Some(method) = method.as_deref() {
        if let Some(host_method) = host_methods.iter().find(|m| **m == method) {
            return match id {
                Some(id) => Routed::Host {
                    id,
                    method: host_method,
                    params: with_envelope(host_method, params),
                    wrapped: false,
                    label: None,
                    expect_generation: None,
                },
                None => Routed::Drop,
            };
        }
        // A rehearsal (`dry_run`, §6.6) is never the shell's to answer,
        // whatever it holds: the shell has no way to run a command without
        // its effect. It is forwarded like any other envelope, and the
        // document's dispatcher answers it as every host does — the
        // envelope checks, then `dry_run_host_command` for a Host-served
        // command, `-32602` for a solitary Kernel-served one. Any
        // `dry_run` but `false` counts, so a malformed one reaches the
        // dispatcher's `-32602` instead of running for real here.
        let rehearsal = params
            .get("dry_run")
            .is_some_and(|d| *d != Value::Bool(false));
        if method == "hew.doc.transact" && !rehearsal {
            let commands = params.get("commands").and_then(Value::as_array);
            if let Some([only]) = commands.map(Vec::as_slice) {
                let inner = only.get("method").and_then(Value::as_str);
                // An envelope the dispatcher would refuse (a bad `label`,
                // `coalesce` or `as`) is forwarded for that refusal, whose
                // text stays the dispatcher's own.
                let answered = host_methods
                    .iter()
                    .find(|m| Some(**m) == inner)
                    .and_then(|m| parse_envelope(&params).map(|tx| (m, tx)));
                if let Some((host_method, mut tx)) = answered {
                    return match id {
                        Some(id) => Routed::Host {
                            id,
                            method: host_method,
                            params: with_envelope(
                                host_method,
                                tx.commands
                                    .pop()
                                    .and_then(|c| c.params)
                                    .unwrap_or_else(|| json!({})),
                            ),
                            wrapped: true,
                            label: tx.label,
                            expect_generation: tx.expect_generation,
                        },
                        None => Routed::Drop,
                    };
                }
            }
        }
    }

    let document = value
        .as_object_mut()
        .and_then(|o| o.remove("document"))
        .and_then(|d| d.as_str().map(str::to_string));
    let stripped = if document.is_some() {
        value.to_string()
    } else {
        line.to_string()
    };
    Routed::Forward {
        line: stripped,
        document,
        needs_reply: id.is_some(),
        is_hello: method.as_deref() == Some("hew.meta.hello"),
        method: method.unwrap_or_default(),
    }
}

fn ok_reply(id: &Value, result: Value) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string()
}

/// A command result in the shape the client's envelope asked for. A
/// wrapped command's result is labeled as the dispatcher labels it: the
/// envelope's `label`, else the method (`transact.rs`).
fn command_reply(
    id: &Value,
    method: &str,
    wrapped: bool,
    label: Option<&str>,
    result: Value,
) -> String {
    if wrapped {
        ok_reply(
            id,
            json!({ "results": [result], "label": label.unwrap_or(method) }),
        )
    } else {
        ok_reply(id, result)
    }
}

fn error_reply(id: &Value, code: i64, message: &str) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }).to_string()
}

/// §4.4's canonical refusal shape, from a [`api::Refusal`]-shaped pair.
fn refusal_reply(id: &Value, method: &str, name: &str, explanation: &str, detail: Value) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": REFUSED,
            "message": "refused",
            "data": {
                "refusal": name,
                "failed_index": 0,
                "failed_method": method,
                "detail": detail,
                "explanation": explanation,
            }
        }
    })
    .to_string()
}

/// A refusal ready to turn into a reply.
#[derive(Debug)]
struct Refused {
    name: &'static str,
    explanation: String,
    detail: Value,
}

impl Refused {
    fn new(name: &'static str, explanation: impl Into<String>) -> Refused {
        Refused {
            name,
            explanation: explanation.into(),
            detail: json!({}),
        }
    }
}

/// Resolves a client's document reference against `documents`: exact id,
/// else exact path, label, or title (the last three only when unambiguous).
/// Identical to `api::resolve_document` — kept here, rather than as a
/// dependency on that crate, because this shell has none on it; the pair
/// are pinned together by the shared fixtures in both test modules.
fn resolve<'a>(documents: &'a [Value], query: &str) -> Result<&'a Value, Refused> {
    let field = |d: &Value, key: &str| d.get(key).and_then(Value::as_str).map(str::to_string);
    if let Some(d) = documents
        .iter()
        .find(|d| field(d, "id").as_deref() == Some(query))
    {
        return Ok(d);
    }
    for key in ["path", "label", "title"] {
        let hits: Vec<&Value> = documents
            .iter()
            .filter(|d| field(d, key).as_deref() == Some(query))
            .collect();
        match hits.as_slice() {
            [] => {}
            [one] => return Ok(one),
            many => {
                let ids: Vec<String> = many.iter().filter_map(|d| field(d, "id")).collect();
                return Err(Refused {
                    name: "ambiguous_document",
                    explanation: format!(
                        "\"{query}\" matches {} documents by {key} ({}); pass one of their ids instead.",
                        many.len(),
                        ids.join(", ")
                    ),
                    detail: json!({ "matches": ids, "documents": documents }),
                });
            }
        }
    }
    Err(Refused {
        name: "unknown_document",
        explanation: format!(
            "No open document is identified by \"{query}\" (match is by id, path, label, or title); hew.meta.documents lists them."
        ),
        detail: json!({ "documents": documents }),
    })
}

/// Replaces a `hello` reply's `documents` with the host-wide list.
fn patch_hello_documents(reply: &str, documents: &[Value]) -> String {
    let Ok(mut value) = serde_json::from_str::<Value>(reply) else {
        return reply.to_string();
    };
    match value.pointer_mut("/result/documents") {
        Some(slot) => {
            *slot = Value::Array(documents.to_vec());
            value.to_string()
        }
        None => reply.to_string(),
    }
}

// ------------------------------------------------------------ per-connection

/// One client connection's routing state. The connection's CURRENT window
/// lives in `LiveApi::conn_window` (shared, so closing a window can detach
/// every connection bound to it); what is here is private to the
/// connection's own thread.
pub(crate) struct ConnRoute {
    pub conn_id: u32,
    /// The client's sanitized `hello`, replayed into each further window
    /// this connection touches.
    hello: Option<String>,
    /// Whether a window has answered the client's `hello`. Until then the
    /// accept-time window may still be starting, and is probed.
    greeted: bool,
    /// Windows holding a wasm-side session for this connection → whether
    /// that session has been attached. The accept-time window starts
    /// opened-but-unattached (the client's own `hello` already went
    /// there); the client attaches it, as it always has.
    opened: HashMap<String, bool>,
    probe_seq: u32,
}

impl ConnRoute {
    /// A connection accepted while `window_label` was the front window: its
    /// session there is opened by the caller (the transport emits
    /// `hew://api-connection-open` itself, before the first frame).
    pub(crate) fn new(conn_id: u32, window_label: &str) -> ConnRoute {
        ConnRoute {
            conn_id,
            hello: None,
            greeted: false,
            opened: HashMap::from([(window_label.to_string(), false)]),
            probe_seq: 0,
        }
    }

    /// Ends every session this connection holds — the transport calls this
    /// once, when the peer goes away.
    pub(crate) fn close_sessions(&mut self, app: &AppHandle) {
        for (label, _) in self.opened.drain() {
            if app.get_webview_window(&label).is_some() {
                let _ = app.emit_to(
                    &label,
                    "hew://api-connection-close",
                    ConnPayload {
                        conn_id: self.conn_id,
                    },
                );
            }
        }
    }
}

/// What the transport does after a frame.
pub(crate) enum Outcome {
    /// A notification — nothing to write.
    NoReply,
    Reply(String),
    /// Write the reply, then close the connection (a timed-out dispatch
    /// is still running; see `synthesize_timeout_reply`).
    ReplyThenClose(String),
    /// A hard transport failure (the window vanished mid-flight): close.
    Close,
}

/// Opens connection `conn_id`'s reply slot: everything its window reports
/// for a waiting frame arrives here until [`close_slot`].
fn open_slot(app: &AppHandle, conn_id: u32) -> mpsc::Receiver<ReplyEvent> {
    let (tx, rx) = mpsc::channel::<ReplyEvent>();
    app.state::<LiveApi>()
        .pending_replies
        .lock()
        .expect("pending_replies mutex")
        .insert(conn_id, tx);
    rx
}

fn close_slot(app: &AppHandle, conn_id: u32) {
    app.state::<LiveApi>()
        .pending_replies
        .lock()
        .expect("pending_replies mutex")
        .remove(&conn_id);
}

/// Sends one frame to `label`'s webview for connection `conn_id` and waits
/// for the matching `hew://api-reply`. Replies are correlated per
/// connection (one request in flight at a time); only a late reply to an
/// abandoned probe is told apart by its id.
fn send_and_await(
    app: &AppHandle,
    label: &str,
    conn_id: u32,
    line: &str,
    timeout: Duration,
) -> Result<String, SendError> {
    let rx = open_slot(app, conn_id);
    let outcome = if send_notification(app, label, conn_id, line) {
        await_reply(&rx, line, timeout, || {
            app.get_webview_window(label).is_some()
        })
    } else {
        Err(SendError::WindowGone)
    };
    close_slot(app, conn_id);
    outcome
}

/// Sends a frame that needs no reply.
fn send_notification(app: &AppHandle, label: &str, conn_id: u32, line: &str) -> bool {
    app.emit_to(
        label,
        "hew://api-frame",
        FramePayload {
            conn_id,
            frame: line,
        },
    )
    .is_ok()
}

/// Sends `conn`'s `hello` to window `label` as soon as the window can take
/// it ([`probe_hello`]), within [`ready_timeout`].
fn hello_window(
    app: &AppHandle,
    conn: &mut ConnRoute,
    label: &str,
    hello: &str,
    first_hello: bool,
) -> Result<String, SendError> {
    let conn_id = conn.conn_id;
    let rx = open_slot(app, conn_id);
    let alive = || app.get_webview_window(label).is_some();
    let outcome = probe_hello(
        hello,
        &mut conn.probe_seq,
        Pace::within(ready_timeout(first_hello)),
        &rx,
        |frame| {
            // Announced on every attempt, not once: a window still booting
            // has no listener yet, so the first announcement can be lost
            // (the bridge treats a repeat as a no-op).
            let _ = app.emit_to(label, "hew://api-connection-open", ConnPayload { conn_id });
            if alive() && send_notification(app, label, conn_id, frame) {
                Ok(())
            } else {
                Err(SendError::WindowGone)
            }
        },
        alive,
    );
    close_slot(app, conn_id);
    outcome
}

/// Makes sure `conn` holds a ready, attached session in window `label`.
///
/// A window that has not finished booting is waited for
/// ([`hello_window`]). An explicitly addressed window is an attached one:
/// the session is attached before the first real frame, so a request that
/// names its document never answers `-32002`.
fn ensure_session(app: &AppHandle, conn: &mut ConnRoute, label: &str) -> Result<(), Refused> {
    let was_open = conn.opened.contains_key(label);
    let result = ensure_session_inner(app, conn, label);
    if result.is_err() && !was_open {
        // A failed attempt may have announced the connection to the window;
        // end that session so the webview does not keep an orphan.
        let _ = app.emit_to(
            label,
            "hew://api-connection-close",
            ConnPayload {
                conn_id: conn.conn_id,
            },
        );
        crate::live::clear_window_subscriptions(app, conn.conn_id, label);
    }
    result
}

fn ensure_session_inner(app: &AppHandle, conn: &mut ConnRoute, label: &str) -> Result<(), Refused> {
    match conn.opened.get(label) {
        Some(true) => return Ok(()),
        Some(false) => return attach_session(app, conn, label),
        None => {}
    }
    let Some(hello) = conn.hello.clone() else {
        return Err(Refused::new(
            "window_not_ready",
            "hew.meta.hello has not completed on this connection yet.",
        ));
    };
    match hello_window(app, conn, label, &hello, false) {
        Ok(reply) if error_code(&reply).is_none() => {}
        Ok(reply) => {
            return Err(Refused::new(
                "window_not_ready",
                format!("The window refused this connection's hello: {reply}"),
            ));
        }
        Err(SendError::Timeout) => {
            return Err(Refused::new(
                "window_not_ready",
                "The window did not finish starting within 45 seconds.",
            ));
        }
        Err(SendError::WindowGone) => {
            return Err(Refused::new(
                "unknown_document",
                "That document's window has closed.",
            ));
        }
    }
    attach_session(app, conn, label)
}

/// Attaches `conn`'s (already hello'd) session in `label` — the wasm-side
/// `hew.doc.attach` — and records it.
fn attach_session(app: &AppHandle, conn: &mut ConnRoute, label: &str) -> Result<(), Refused> {
    conn.probe_seq += 1;
    let attach = json!({
        "jsonrpc": "2.0",
        "id": format!("{PROBE_ID}{}", conn.probe_seq),
        "method": "hew.doc.attach",
        "params": {}
    })
    .to_string();
    match send_and_await(app, label, conn.conn_id, &attach, REPLY_TIMEOUT) {
        Ok(reply) if error_code(&reply).is_none() => {
            conn.opened.insert(label.to_string(), true);
            Ok(())
        }
        Ok(reply) => Err(Refused::new(
            "window_not_ready",
            format!("The window refused the attach: {reply}"),
        )),
        Err(e) => {
            if matches!(e, SendError::Timeout) {
                // The attach may still be waiting in the window (queued
                // behind a plugin command): end this connection's session
                // there, so the webview drops it and its late reply can
                // never answer a later request. The next use opens a fresh
                // session.
                let _ = app.emit_to(
                    label,
                    "hew://api-connection-close",
                    ConnPayload {
                        conn_id: conn.conn_id,
                    },
                );
                conn.opened.remove(label);
                crate::live::clear_window_subscriptions(app, conn.conn_id, label);
            }
            Err(Refused::new(
                "window_not_ready",
                "The window did not accept the attach.",
            ))
        }
    }
}

// ------------------------------------------------------------ app-side facts

fn windows_facts(app: &AppHandle) -> Vec<WindowFacts> {
    let paths = crate::document_paths_snapshot(app);
    crate::window_list(app)
        .into_iter()
        .map(|w| WindowFacts {
            path: paths.get(&w.label).cloned(),
            label: w.label,
            title: strip_dirty_mark(&w.title),
        })
        .collect()
}

/// A window's title carries the "• " unsaved mark (`deriveTitle`,
/// app/src/io/documentSession.ts); the API reports that as `dirty`, so the
/// `title` is the bare document name.
fn strip_dirty_mark(title: &str) -> String {
    title.strip_prefix("• ").unwrap_or(title).to_string()
}

fn front_label(app: &AppHandle) -> Option<String> {
    crate::active_document_window(app).map(|w| w.label().to_string())
}

fn current_window(app: &AppHandle, conn_id: u32) -> Option<String> {
    let label = app
        .state::<LiveApi>()
        .conn_window
        .lock()
        .expect("conn_window mutex")
        .get(&conn_id)
        .cloned()?;
    if app.get_webview_window(&label).is_some() {
        Some(label)
    } else {
        // The window closed under the connection: detach it (§4.2 —
        // subsequent requests answer -32002).
        app.state::<LiveApi>()
            .conn_window
            .lock()
            .expect("conn_window mutex")
            .remove(&conn_id);
        None
    }
}

fn set_current_window(app: &AppHandle, conn_id: u32, label: &str) {
    app.state::<LiveApi>()
        .conn_window
        .lock()
        .expect("conn_window mutex")
        .insert(conn_id, label.to_string());
}

/// The document list from `conn`'s point of view. `attached` is the
/// connection's current document only once its session there is actually
/// attached (the accept-time window is bound but not yet attached until the
/// client says so — a request to it would still answer -32002).
fn documents_for(app: &AppHandle, conn: &ConnRoute) -> Vec<Value> {
    let attached =
        current_window(app, conn.conn_id).filter(|label| conn.opened.get(label) == Some(&true));
    let windows = windows_facts(app);
    let front = front_label(app);
    let state = app.state::<LiveApi>();
    let mut docs = state.docs.lock().expect("docs mutex");
    build_documents(&mut docs, &windows, front.as_deref(), attached.as_deref())
}

fn label_of_document(app: &AppHandle, document: &Value) -> Option<String> {
    let id = document.get("id")?.as_str()?;
    let state = app.state::<LiveApi>();
    let docs = state.docs.lock().expect("docs mutex");
    docs.ids
        .iter()
        .find(|(_, v)| v.as_str() == id)
        .map(|(label, _)| label.clone())
}

/// Resolves the `document` param (or, absent, the connection's current
/// window) to a window label and its list entry.
fn target_of(
    app: &AppHandle,
    conn: &ConnRoute,
    named: Option<&str>,
) -> Result<(String, Value), Refused> {
    let documents = documents_for(app, conn);
    match named {
        Some(query) => {
            let found = resolve(&documents, query)?.clone();
            let label = label_of_document(app, &found)
                .ok_or_else(|| Refused::new("unknown_document", "That document is gone."))?;
            Ok((label, found))
        }
        None => {
            let label = current_window(app, conn.conn_id).ok_or_else(|| {
                Refused::new(
                    "unknown_document",
                    "This connection is not attached to a document; pass `document`.",
                )
            })?;
            let entry = documents
                .into_iter()
                .find(|d| label_of_document(app, d).as_deref() == Some(label.as_str()))
                .ok_or_else(|| Refused::new("unknown_document", "That document is gone."))?;
            Ok((label, entry))
        }
    }
}

fn entry_for_label(app: &AppHandle, conn: &ConnRoute, label: &str) -> Value {
    documents_for(app, conn)
        .into_iter()
        .find(|d| label_of_document(app, d).as_deref() == Some(label))
        .unwrap_or_else(|| json!({}))
}

// ------------------------------------------------------------ webview ops

/// Why a webview-side operation did not complete. `detail` is the
/// answer's own (`{}` when it has none).
#[derive(Debug)]
struct OpError {
    refusal: String,
    message: String,
    detail: Value,
}

/// Reads a window's answer that an operation did not complete; what it
/// leaves out reads as `window_not_ready`.
fn op_error(answer: &Value) -> OpError {
    let text = |key: &str, default: &str| {
        answer
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or(default)
            .to_string()
    };
    OpError {
        refusal: text("refusal", "window_not_ready"),
        message: text("message", "The window could not do that."),
        detail: answer.get("detail").cloned().unwrap_or_else(|| json!({})),
    }
}

/// An operation's `generation_moved`, which reaches the client as the
/// probe's does; any other refusal is the command's to name.
fn generation_refusal(e: &OpError) -> Option<Refused> {
    (e.refusal == "generation_moved").then(|| Refused {
        name: "generation_moved",
        explanation: e.message.clone(),
        detail: e.detail.clone(),
    })
}

/// The name each shell-answered command gives a window's refusal. A refusal
/// the command can pass on keeps its name (`document_busy` among them: the
/// window is held by a plugin command or a `.skp` still opening, and the
/// client may try again); anything else is the command's own failure.
fn close_refusal_name(refusal: &str) -> &'static str {
    match refusal {
        "document_busy" => "document_busy",
        "unsaved_changes" => "unsaved_changes",
        "unknown_document" => "unknown_document",
        _ => "window_not_ready",
    }
}

/// See [`close_refusal_name`].
fn save_refusal_name(refusal: &str) -> &'static str {
    match refusal {
        "document_busy" => "document_busy",
        "unknown_document" => "unknown_document",
        "format_mismatch" => "format_mismatch",
        _ => "save_failed",
    }
}

/// See [`close_refusal_name`].
fn revert_refusal_name(refusal: &str) -> &'static str {
    match refusal {
        "document_busy" => "document_busy",
        "unknown_document" => "unknown_document",
        "nothing_to_revert" => "nothing_to_revert",
        _ => "load_failed",
    }
}

/// A client's `expect_generation`, checked by the probe against the
/// document in `window`, which a command's operation hands on to the
/// window to compare again just before it acts.
#[derive(Debug, Clone, PartialEq)]
struct CarriedGeneration {
    window: String,
    expect_generation: u64,
}

/// `args` for a command's next operation in `op_window`. Only the first
/// operation carries the generation (taken on the first call, whatever its
/// window), so a command that sends two cannot refuse its own second step;
/// and only into the probed window, since another window's document has a
/// generation of its own (an explicit `params.document` naming another
/// document is checked against the envelope's, as HEW_API.md §6.5 means).
fn op_args(args: Value, op_window: &str, carried: &mut Option<CarriedGeneration>) -> Value {
    let mut args = args;
    if let Some(c) = carried.take() {
        if c.window == op_window {
            if let Some(object) = args.as_object_mut() {
                object.insert("expect_generation".into(), json!(c.expect_generation));
            }
        }
    }
    args
}

/// Asks `label`'s webview to run one operation that only it can do with
/// the document's real state (load a file into the live session, decide
/// whether closing would lose work) and waits for its answer.
fn run_op(app: &AppHandle, label: &str, op: &str, args: Value) -> Result<Value, OpError> {
    run_op_within(app, label, op, args, OP_TIMEOUT)
}

/// [`run_op`] with its own patience.
fn run_op_within(
    app: &AppHandle,
    label: &str,
    op: &str,
    args: Value,
    timeout: Duration,
) -> Result<Value, OpError> {
    let state = app.state::<LiveApi>();
    let op_id = state.next_op_id.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = mpsc::channel::<Value>();
    state
        .pending_ops
        .lock()
        .expect("pending_ops mutex")
        .insert(op_id, tx);
    if app
        .emit_to(
            label,
            "hew://api-op",
            json!({ "opId": op_id, "op": op, "args": args }),
        )
        .is_err()
    {
        state
            .pending_ops
            .lock()
            .expect("pending_ops mutex")
            .remove(&op_id);
        return Err(OpError {
            refusal: "unknown_document".into(),
            message: "That document's window has closed.".into(),
            detail: json!({}),
        });
    }
    let outcome = rx.recv_timeout(timeout);
    state
        .pending_ops
        .lock()
        .expect("pending_ops mutex")
        .remove(&op_id);
    match outcome {
        Ok(v) if v.get("ok").and_then(Value::as_bool) == Some(true) => Ok(v),
        Ok(v) => Err(op_error(&v)),
        Err(_) => Err(OpError {
            refusal: "window_not_ready".into(),
            message: "The window did not answer in time.".into(),
            detail: json!({}),
        }),
    }
}

// --------------------------------------------------------------- host commands

fn wants_front(params: &Value) -> Result<bool, Refused> {
    match params.get("focus").and_then(Value::as_str) {
        None | Some("background") => Ok(false),
        Some("front") => Ok(true),
        Some(other) => Err(Refused::new(
            "invalid_focus",
            format!("`focus` is \"background\" or \"front\", not \"{other}\"."),
        )),
    }
}

fn record_label(app: &AppHandle, window_label: &str, params: &Value) {
    if let Some(label) = params.get("label").and_then(Value::as_str) {
        app.state::<LiveApi>()
            .docs
            .lock()
            .expect("docs mutex")
            .labels
            .insert(window_label.to_string(), label.to_string());
    }
}

/// Creates a blank document window for an API client and returns its
/// label. Unless `front`, the new window is created unfocused and slotted
/// behind the user's front window (macOS orders it there exactly; elsewhere
/// the front window is re-raised, which needs the app to have been active).
fn create_window(app: &AppHandle, front: bool) -> Result<String, Refused> {
    let anchor = crate::active_document_window(app).ok_or_else(|| {
        Refused::new(
            "host_capability_missing",
            "No document window is open to create the new one beside.",
        )
    })?;
    #[cfg(not(target_os = "macos"))]
    let was_focused = anchor.is_focused().unwrap_or(false);
    let anchor_label = anchor.label().to_string();
    let label = tauri::async_runtime::block_on(crate::create_document_window(
        app,
        Some(&anchor),
        None,
        front,
    ))
    .map_err(|e| {
        Refused::new(
            "window_not_ready",
            format!("Could not create a window: {e}"),
        )
    })?;
    if front {
        wait_until_focused(app, &label);
    } else {
        #[cfg(target_os = "macos")]
        crate::order_window_behind(app, &label, &anchor_label);
        #[cfg(not(target_os = "macos"))]
        if was_focused {
            let _ = crate::refocus_window(app, &anchor_label);
        }
    }
    Ok(label)
}

/// How long a `focus: "front"` request waits for the window system to report
/// the window focused. Focus changes land asynchronously, so a document list
/// read straight after `set_focus` still sees the old window in front.
const FOCUS_SETTLE: Duration = Duration::from_millis(1000);

/// Polls (bounded by [`FOCUS_SETTLE`]) until `label` reports itself focused,
/// so the next `hew.meta.documents` names it as `front` (KB-5). A window
/// that never takes focus (the app is in the background) just times out.
fn wait_until_focused(app: &AppHandle, label: &str) {
    let deadline = Instant::now() + FOCUS_SETTLE;
    while Instant::now() < deadline {
        match app.get_webview_window(label) {
            Some(w) if !w.is_focused().unwrap_or(false) => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => return,
        }
    }
}

/// The document entry a close refusal carries. An `unsaved_changes` refusal
/// is the window's own answer that it has unsaved work, so the entry says
/// so even when the shell's cached flag (pushed by the webview after a
/// render) has not caught up (KB-5).
fn refusal_entry(entry: Value, refusal: &str) -> Value {
    let mut entry = entry;
    if refusal == "unsaved_changes" {
        entry["dirty"] = Value::Bool(true);
    }
    entry
}

fn destroy_window(app: &AppHandle, label: &str) {
    if let Some(w) = app.get_webview_window(label) {
        let _ = w.destroy();
    }
}

fn cmd_new_inner(app: &AppHandle, conn: &mut ConnRoute, params: &Value) -> Result<Value, Refused> {
    let front = wants_front(params)?;
    let label = create_window(app, front)?;
    record_label(app, &label, params);
    if let Err(e) = ensure_session(app, conn, &label) {
        destroy_window(app, &label);
        return Err(e);
    }
    set_current_window(app, conn.conn_id, &label);
    Ok(json!({ "document": entry_for_label(app, conn, &label) }))
}

fn cmd_open_inner(app: &AppHandle, conn: &mut ConnRoute, params: &Value) -> Result<Value, Refused> {
    let front = wants_front(params)?;
    let Some(path) = params.get("path").and_then(Value::as_str) else {
        return Err(Refused::new("invalid_path", "`path` is required."));
    };
    if !std::path::Path::new(path).is_absolute() {
        return Err(Refused::new(
            "invalid_path",
            "`path` must be absolute: the app's working directory is not the caller's (hew-cli makes it absolute for you).",
        ));
    }
    // A `.hew` document, or a `.skp` opened as the document's own file
    // (the app's open-skp path); other formats merge through hew.doc.import.
    let is_document = |p: &str| {
        let lower = p.to_ascii_lowercase();
        lower.ends_with(".hew") || lower.ends_with(".skp")
    };
    if !is_document(path) {
        return Err(Refused::new(
            "load_failed",
            "hew.doc.open opens .hew and .skp documents; use hew.doc.import to merge other formats.",
        ));
    }
    // The same file is already open in a window: attach to it rather than
    // opening a second writer on one file.
    if let Some(existing) = crate::window_label_for_path(app, path) {
        ensure_session(app, conn, &existing)?;
        set_current_window(app, conn.conn_id, &existing);
        record_label(app, &existing, params);
        if front {
            let _ = crate::focus_window_by_label(app, &existing);
            wait_until_focused(app, &existing);
        }
        // What the load changed to open the file, as that window's own
        // document reports it (zeros if the window cannot say).
        // A short, bounded wait: the attach never waits on a busy window.
        let reply = run_op_within(app, &existing, "load_notes", json!({}), LOAD_NOTES_TIMEOUT);
        let last_known = app
            .state::<LiveApi>()
            .docs
            .lock()
            .expect("docs mutex")
            .load_notes
            .get(&existing)
            .cloned();
        let notes = attach_load_notes(reply, last_known.as_ref());
        return Ok(json!({
            "document": entry_for_label(app, conn, &existing),
            "already_open": true,
            "load_notes": notes,
        }));
    }
    // Validate before granting anything: the file must exist, and what it
    // resolves to (a symlink named *.hew or *.skp included) must itself be
    // a document file. Only then does the approval — which stands in for
    // the native dialog pick — go in, and for write too, since the
    // document is opened bound to this path and its Save writes back to it.
    let canonical = match std::fs::canonicalize(path) {
        Ok(c) if c.is_file() && is_document(&c.to_string_lossy()) => c,
        Ok(_) => {
            return Err(Refused::new(
                "load_failed",
                format!("{path}: not a .hew or .skp file"),
            ));
        }
        Err(e) => return Err(Refused::new("load_failed", format!("{path}: {e}"))),
    };
    crate::approve_file(app, &canonical, true);
    let label = create_window(app, front)?;
    // Claim the path for the new window NOW, before its (slow) load, so a
    // second open of the same file attaches to this window instead of
    // racing it into a second writer.
    crate::claim_document_path(app, &label, path);
    record_label(app, &label, params);
    if let Err(e) = ensure_session(app, conn, &label) {
        destroy_window(app, &label);
        return Err(e);
    }
    // The window answered a probe, so its bridge is listening: tell it its
    // document's id before the load, whose `document_opened` names it (the
    // window's own `frontend_ready` report can land after the load).
    emit_document_id(app, &label);
    // The title the window has before the load cannot be the loaded file's.
    let before = crate::window_list(app)
        .into_iter()
        .find(|w| w.label == label)
        .map(|w| strip_dirty_mark(&w.title))
        .unwrap_or_default();
    let opened = match run_op(app, &label, "open", json!({ "path": path })) {
        Ok(reply) => reply,
        Err(e) => {
            destroy_window(app, &label);
            return Err(Refused::new(
                if e.refusal == "load_failed" {
                    "load_failed"
                } else {
                    "window_not_ready"
                },
                format!("{path}: {}", e.message),
            ));
        }
    };
    wait_for_title(app, &label, path, &before);
    set_current_window(app, conn.conn_id, &label);
    let notes = load_notes_of(&opened);
    app.state::<LiveApi>()
        .docs
        .lock()
        .expect("docs mutex")
        .load_notes
        .insert(label.clone(), notes.clone());
    Ok(json!({
        "document": entry_for_label(app, conn, &label),
        "load_notes": notes,
    }))
}

/// An attach's `load_notes`: the window's own answer, or, when it did not
/// answer in time or failed, the counts the shell kept from the `open` it
/// ran in that window, else zeros.
fn attach_load_notes(reply: Result<Value, OpError>, last_known: Option<&Value>) -> Value {
    match reply {
        Ok(reply) => load_notes_of(&reply),
        Err(_) => last_known
            .map(|n| load_notes_of(&json!({ "loadNotes": n })))
            .unwrap_or_else(|| load_notes_of(&Value::Null)),
    }
}

/// `hew.doc.open`'s `load_notes` from a window's op reply (its `loadNotes`,
/// the document's `load_notes_json()`): exactly the two counts, each a
/// non-negative integer, 0 where the reply has none.
fn load_notes_of(reply: &Value) -> Value {
    let count = |key: &str| {
        reply
            .get("loadNotes")
            .and_then(|n| n.get(key))
            .and_then(Value::as_u64)
            .unwrap_or(0)
    };
    json!({
        "groups_untangled": count("groups_untangled"),
        "items_in_two_groups": count("items_in_two_groups"),
    })
}

/// A freshly loaded document's title reaches the shell a beat after the
/// load itself (the webview pushes it from an effect); give it a moment
/// so the entry `hew.doc.open` answers with names the document rather than
/// "Untitled". Best-effort: a slow push just means the stale title.
fn wait_for_title(app: &AppHandle, label: &str, path: &str, before: &str) {
    let deadline = Instant::now() + Duration::from_millis(2000);
    while Instant::now() < deadline {
        let titled = crate::window_list(app).into_iter().any(|w| {
            w.label == label && names_opened_file(&strip_dirty_mark(&w.title), path, before)
        });
        if titled {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Whether a window's title (dirty mark stripped) names the file at `path`.
/// A file that opened as the document's own titles its window with its
/// name, which counts anywhere in the title. One that opened only in part
/// has no file of its own and titles it with its name less the extension.
/// The shell cannot tell the two opens apart (the load's reply does not
/// say), so the shorter name is tried for every open, but only as a whole
/// name, not as part of a longer one, and never in a title the window had
/// before the load (`before`) or when it is one of the words a new
/// window's first titles are made of ("Hew", "Untitled", the preview
/// build's "Preview"): any of those would end the wait before the loaded
/// document's title arrives. Such a file opened in part waits out the
/// timeout instead.
fn names_opened_file(title: &str, path: &str, before: &str) -> bool {
    let p = std::path::Path::new(path);
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let stem = p.file_stem().and_then(|n| n.to_str()).unwrap_or_default();
    let apart = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric() && !"-_.".contains(c));
    let placeholder = ["Hew", "Untitled", "Preview"]
        .iter()
        .any(|w| w.eq_ignore_ascii_case(stem));
    title.contains(name)
        || (!stem.is_empty()
            && !placeholder
            && title != before
            && title.match_indices(stem).any(|(i, _)| {
                apart(title[..i].chars().next_back())
                    && apart(title[i + stem.len()..].chars().next())
            }))
}

/// The window-lifecycle commands run one at a time across connections: the
/// last-document check, the already-open check, and window creation each
/// read state the others change.
fn cmd_new(app: &AppHandle, conn: &mut ConnRoute, params: &Value) -> Result<Value, Refused> {
    let state = app.state::<LiveApi>();
    let _lifecycle = state.window_ops.lock().unwrap_or_else(|e| e.into_inner());
    cmd_new_inner(app, conn, params)
}

fn cmd_open(app: &AppHandle, conn: &mut ConnRoute, params: &Value) -> Result<Value, Refused> {
    let state = app.state::<LiveApi>();
    let _lifecycle = state.window_ops.lock().unwrap_or_else(|e| e.into_inner());
    cmd_open_inner(app, conn, params)
}

fn cmd_close(
    app: &AppHandle,
    conn: &mut ConnRoute,
    params: &Value,
    carried: Option<CarriedGeneration>,
) -> Result<Value, Refused> {
    let state = app.state::<LiveApi>();
    let _lifecycle = state.window_ops.lock().unwrap_or_else(|e| e.into_inner());
    cmd_close_inner(app, conn, params, carried)
}

fn cmd_attach(app: &AppHandle, conn: &mut ConnRoute, params: &Value) -> Result<Value, Refused> {
    if let Some(extra) = params
        .as_object()
        .and_then(|o| o.keys().find(|k| k.as_str() != "document"))
    {
        return Err(Refused::new(
            "invalid_params",
            format!("unknown field `{extra}`"),
        ));
    }
    let named = params.get("document").and_then(Value::as_str);
    let (label, _) = match named {
        Some(_) => target_of(app, conn, named)?,
        None => match current_window(app, conn.conn_id) {
            // No argument: stay on (or fall back to) the current window.
            Some(_) => target_of(app, conn, None)?,
            None => {
                let front = front_label(app).ok_or_else(|| {
                    Refused::new("unknown_document", "No document window is open.")
                })?;
                let documents = documents_for(app, conn);
                let entry = documents
                    .into_iter()
                    .find(|d| label_of_document(app, d).as_deref() == Some(front.as_str()))
                    .unwrap_or_else(|| json!({}));
                (front, entry)
            }
        },
    };
    ensure_session(app, conn, &label)?;
    set_current_window(app, conn.conn_id, &label);
    Ok(json!({ "document": entry_for_label(app, conn, &label) }))
}

fn cmd_close_inner(
    app: &AppHandle,
    conn: &mut ConnRoute,
    params: &Value,
    carried: Option<CarriedGeneration>,
) -> Result<Value, Refused> {
    let mut carried = carried;
    let named = params.get("document").and_then(Value::as_str);
    let discard = params
        .get("discard")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let (label, entry) = target_of(app, conn, named)?;
    if windows_facts(app).len() <= 1 {
        return Err(Refused::new(
            "last_document",
            "That is the only open document; closing it would leave nothing for a live connection to attach to. Close it from the app, or open another document first.",
        ));
    }
    // No session is needed to close a window (the op channel is its own),
    // so a wedged webview cannot hold this up the way it would a request.
    // A window that does not answer within a moment is wedged: with
    // `discard` the shell destroys it itself — the one way to close a
    // document whose page has hung — and says nothing was saved.
    if let Err(e) = run_op_within(
        app,
        &label,
        "close",
        op_args(json!({ "discard": discard }), &label, &mut carried),
        CLOSE_ANSWER_TIMEOUT,
    ) {
        // The document moved since the client read it: nothing is closed,
        // and a wedged-window discard does not apply.
        if let Some(r) = generation_refusal(&e) {
            return Err(r);
        }
        if discard && e.refusal == "window_not_ready" {
            crate::clear_recovery_for_label(app, &label);
            destroy_window(app, &label);
        } else {
            let name = close_refusal_name(&e.refusal);
            return Err(Refused {
                name,
                explanation: e.message,
                detail: json!({ "document": refusal_entry(entry, name) }),
            });
        }
    }
    // The webview destroys its own window after answering; wait for it so
    // the list the next call sees is already without it.
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.get_webview_window(&label).is_some() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(40));
    }
    app.state::<LiveApi>()
        .conn_window
        .lock()
        .expect("conn_window mutex")
        .retain(|_, l| *l != label);
    conn.opened.remove(&label);
    Ok(json!({ "closed": entry }))
}

/// Whether the app should perform this `hew.doc.save` itself: always when a
/// `path` was named, and for a bare save when the target document already
/// has a file to save back to.
fn save_is_app_side(app: &AppHandle, conn: &ConnRoute, params: &Value) -> bool {
    // Handing the bytes back writes nothing: the dispatcher does it.
    if params.get("return_bytes").and_then(Value::as_bool) == Some(true) {
        return false;
    }
    if params.get("path").and_then(Value::as_str).is_some() {
        return true;
    }
    let named = params.get("document").and_then(Value::as_str);
    match target_of(app, conn, named) {
        Ok((label, _)) => crate::document_paths_snapshot(app).contains_key(&label),
        Err(_) => false,
    }
}

/// Whether the app should perform this `hew.doc.revert`: the target document
/// has a file to re-read.
fn revert_is_app_side(app: &AppHandle, conn: &ConnRoute, params: &Value) -> bool {
    let named = params.get("document").and_then(Value::as_str);
    match target_of(app, conn, named) {
        Ok((label, _)) => crate::document_paths_snapshot(app).contains_key(&label),
        Err(_) => false,
    }
}

/// The display length formats `hew.doc.save`'s `units` names: keep in step
/// with `crates/api`'s `LENGTH_FORMATS`, which this crate does not depend
/// on (`app/src/settings/units.ts`'s `LengthFormat` is the third copy).
const LENGTH_FORMATS: &[&str] = &["m", "cm", "mm", "arch", "frac_in", "dec_in"];

/// The SketchUp versions a file is saved as, newest first, by the public
/// number (the year for 2013 to 2027, the number for 3 to 8): keep in step
/// with `crates/api`'s `SKP_VERSIONS`, which this crate does not depend on.
/// Adding a version is one number here and there.
const SKP_VERSIONS: &[u16] = &[
    2027, 2026, 2025, 2024, 2023, 2022, 2021, 2020, 2019, 2018, 2017, 2016, 2015, 2014, 2013, 8, 7,
    6, 5, 4, 3,
];

/// Every name `hew.doc.save`'s `format` takes: `hew`, `skp`, then
/// `skp2027` down to `skp2013` and `skp8` down to `skp3`.
fn doc_format_names() -> Vec<String> {
    ["hew".to_string(), "skp".to_string()]
        .into_iter()
        .chain(SKP_VERSIONS.iter().map(|n| format!("skp{n}")))
        .collect()
}

/// Whether a format takes the deprecated `compat`: bare `skp` (where it
/// writes `skp2026`) and the container years `skp2021` to `skp2027` (no
/// effect). `hew` and the versions before SketchUp 2021 refuse it.
fn format_takes_compat(name: &str) -> bool {
    name == "skp"
        || name
            .strip_prefix("skp")
            .and_then(|n| n.parse::<u16>().ok())
            .is_some_and(|n| (2021..=2027).contains(&n))
}

fn is_doc_format(name: &str) -> bool {
    doc_format_names().iter().any(|n| n == name)
}

/// `hew.doc.save` in the desktop app: the window saves through its own save
/// path — the file is written, the unsaved mark cleared, the document bound
/// to the file (title, recents, "open the same file" focus) exactly as if
/// the user had pressed Save — instead of handing bytes to a client that
/// would leave the app still calling the document dirty.
fn cmd_save(
    app: &AppHandle,
    conn: &mut ConnRoute,
    params: &Value,
    carried: Option<CarriedGeneration>,
) -> Result<Value, Refused> {
    let mut carried = carried;
    if let Some(extra) = params.as_object().and_then(|o| {
        o.keys().find(|k| {
            !matches!(
                k.as_str(),
                "path" | "document" | "copy" | "format" | "units" | "compat"
            )
        })
    }) {
        return Err(Refused::new(
            "invalid_params",
            format!("unknown field `{extra}`"),
        ));
    }
    let named = params.get("document").and_then(Value::as_str);
    let (label, entry) = target_of(app, conn, named)?;
    let path = params.get("path").and_then(Value::as_str);
    let copy = params.get("copy").and_then(Value::as_bool).unwrap_or(false);
    if copy && path.is_none() {
        return Err(Refused::new("invalid_params", "`copy` needs a `path`"));
    }
    // The same `format` and `units` the headless host takes; the window
    // resolves what they leave open (the document's own container).
    let format = params.get("format").and_then(Value::as_str);
    if params.get("format").is_some() && !format.is_some_and(is_doc_format) {
        return Err(Refused::new(
            "invalid_params",
            format!("`format` is one of {:?}", doc_format_names()),
        ));
    }
    let units = params.get("units").and_then(Value::as_str);
    if params.get("units").is_some() && !units.is_some_and(|u| LENGTH_FORMATS.contains(&u)) {
        return Err(Refused::new(
            "invalid_params",
            format!("`units` is one of {LENGTH_FORMATS:?}"),
        ));
    }
    let compat = params.get("compat").and_then(Value::as_bool);
    if params.get("compat").is_some() && compat.is_none() {
        return Err(Refused::new("invalid_params", "`compat` is a boolean"));
    }
    if compat == Some(true) && !format.is_none_or(format_takes_compat) {
        return Err(Refused::new(
            "invalid_params",
            "`compat` is deprecated and applies to format \"skp\", where it writes \"skp2026\"; name the version instead",
        ));
    }
    if let Some(path) = path {
        if !std::path::Path::new(path).is_absolute() {
            return Err(Refused::new(
                "invalid_path",
                "`path` must be absolute: the app's working directory is not the caller's (hew-cli makes it absolute for you).",
            ));
        }
        // A document is saved to a .hew or .skp file: without this an
        // authenticated client could point Save at any file the user owns
        // and have the app overwrite it with document bytes.
        let lower = path.to_ascii_lowercase();
        let skp = lower.ends_with(".skp");
        if !skp && !lower.ends_with(".hew") {
            return Err(Refused::new(
                "invalid_path",
                "`path` must end in .hew or .skp — hew.doc.save writes a Hew or SketchUp document.",
            ));
        }
        // One format's bytes never go under the other's extension.
        if format.is_some_and(|f| (f != "hew") != skp) {
            return Err(Refused::new(
                "format_mismatch",
                format!(
                    "`format` {} contradicts the extension of {path}",
                    format.unwrap_or("")
                ),
            ));
        }
        if !std::path::Path::new(path)
            .parent()
            .is_some_and(|dir| dir.is_dir())
        {
            return Err(Refused {
                name: "save_failed",
                explanation: format!("{path}: the folder does not exist"),
                detail: json!({ "path": path }),
            });
        }
        // Two windows must never be two writers of one file (the same rule
        // `hew.doc.open` keeps): refuse a path another window holds.
        if let Some(holder) = crate::window_label_for_path(app, path) {
            if holder != label {
                return Err(Refused {
                    name: "file_open_elsewhere",
                    explanation: format!(
                        "{path} is open in another window; saving there would leave two windows writing one file."
                    ),
                    detail: json!({ "document": entry }),
                });
            }
        }
        // The authenticated client holds the user's filesystem rights; this
        // stands in for the Save As dialog's approval of the destination.
        crate::approve_file(app, std::path::Path::new(path), true);
    }
    let mut op = json!({ "path": path, "copy": copy });
    if let Some(f) = format {
        op["format"] = json!(f);
    }
    if let Some(u) = units {
        op["units"] = json!(u);
    }
    if let Some(c) = compat {
        op["compat"] = json!(c);
    }
    match run_op(app, &label, "save", op_args(op, &label, &mut carried)) {
        Ok(reply) => Ok(save_result(&reply)),
        Err(e) => {
            if let Some(r) = generation_refusal(&e) {
                return Err(r);
            }
            Err(Refused {
                name: save_refusal_name(&e.refusal),
                explanation: e.message,
                detail: json!({ "document": entry }),
            })
        }
    }
}

/// `hew.doc.save`'s result from a window's op reply: what a SketchUp file
/// could not hold and what its version left out, when the window sent them.
fn save_result(reply: &Value) -> Value {
    let mut out = json!({});
    for key in ["simplified", "writer_notes"] {
        if let Some(v) = reply.get(key) {
            out[key] = v.clone();
        }
    }
    out
}

/// `hew.doc.revert` in the desktop app: the window re-reads its own file
/// through the open path the UI uses and clears its history, keeping its
/// camera and panels. Only reached for a document that has a file; one
/// without falls through to the dispatcher, which refuses
/// `nothing_to_revert`. The window refuses the same way for a document
/// with no changes, as only it knows.
fn cmd_revert(
    app: &AppHandle,
    conn: &mut ConnRoute,
    params: &Value,
    carried: Option<CarriedGeneration>,
) -> Result<Value, Refused> {
    let mut carried = carried;
    if let Some(extra) = params
        .as_object()
        .and_then(|o| o.keys().find(|k| k.as_str() != "document"))
    {
        return Err(Refused::new(
            "invalid_params",
            format!("unknown field `{extra}`"),
        ));
    }
    let named = params.get("document").and_then(Value::as_str);
    let (label, entry) = target_of(app, conn, named)?;
    if let Err(e) = run_op(
        app,
        &label,
        "revert",
        op_args(json!({}), &label, &mut carried),
    ) {
        if let Some(r) = generation_refusal(&e) {
            return Err(r);
        }
        return Err(Refused {
            name: revert_refusal_name(&e.refusal),
            explanation: e.message,
            detail: json!({ "document": entry }),
        });
    }
    Ok(json!({}))
}

fn cmd_focus(app: &AppHandle, conn: &mut ConnRoute, params: &Value) -> Result<Value, Refused> {
    let named = params.get("document").and_then(Value::as_str);
    let (label, _) = target_of(app, conn, named)?;
    crate::focus_window_by_label(app, &label).map_err(|e| Refused::new("window_not_ready", e))?;
    Ok(json!({ "document": entry_for_label(app, conn, &label) }))
}

/// Runs a shell-answered command. `carried` is the envelope's checked
/// `expect_generation`, handed only to `save`, `revert` and `close`, whose
/// operation the window runs against the document's state.
fn run_host_command(
    app: &AppHandle,
    conn: &mut ConnRoute,
    method: &str,
    params: &Value,
    carried: Option<CarriedGeneration>,
) -> Result<Value, Refused> {
    match method {
        "hew.meta.documents" => Ok(json!({ "documents": documents_for(app, conn) })),
        "hew.doc.attach" => cmd_attach(app, conn, params),
        "hew.doc.new" => cmd_new(app, conn, params),
        "hew.doc.open" => cmd_open(app, conn, params),
        "hew.doc.close" => cmd_close(app, conn, params, carried),
        "hew.doc.focus" => cmd_focus(app, conn, params),
        "hew.doc.save" => cmd_save(app, conn, params, carried),
        "hew.doc.revert" => cmd_revert(app, conn, params, carried),
        "hew.plugin.list" => cmd_plugin_list(app),
        "hew.plugin.dev" => cmd_plugin_dev(app, params),
        "hew.plugin.activity" => cmd_plugin_activity(app, params),
        "hew.plugin.console" => cmd_plugin_console(app, params),
        "hew.plugin.reload" => cmd_plugin_reload(app, params),
        _ => Err(Refused::new("unimplemented", method.to_string())),
    }
}

fn plugin_state(
    app: &AppHandle,
) -> Result<tauri::State<'_, crate::plugins::plugins::PluginState>, Refused> {
    app.try_state::<crate::plugins::plugins::PluginState>()
        .ok_or_else(|| Refused::new("plugins_disabled", "Plugins are not available."))
}

fn bus_refused(r: crate::plugins::plugins::BusRefusal) -> Refused {
    Refused::new(r.name, r.explanation)
}

/// `hew.plugin.list`: read-only.
fn cmd_plugin_list(app: &AppHandle) -> Result<Value, Refused> {
    let state = plugin_state(app)?;
    crate::plugins::plugins::bus_list(&state, crate::plugins::plugins::now_ms())
        .map_err(bus_refused)
}

/// `hew.plugin.dev {path}`: records the request and shows it in every
/// window, and brings the active document window forward for a new one; the
/// person takes it from there. Nothing is staged, picked or
/// read here.
fn cmd_plugin_dev(app: &AppHandle, params: &Value) -> Result<Value, Refused> {
    use crate::plugins::plugins;
    let state = plugin_state(app)?;
    let shown = plugins::bus_dev(&state, params, plugins::now_ms()).map_err(bus_refused)?;
    plugins::announce_dev_request(
        &plugins::app_events(app),
        shown,
        front_label(app).as_deref(),
    );
    Ok(json!({ "status": "awaiting_user" }))
}

/// `hew.plugin.activity {id}`: read-only.
fn cmd_plugin_activity(app: &AppHandle, params: &Value) -> Result<Value, Refused> {
    let state = plugin_state(app)?;
    crate::plugins::plugin_data::bus_activity(&state, params).map_err(bus_refused)
}

/// `hew.plugin.console {id, limit?}`: read-only.
fn cmd_plugin_console(app: &AppHandle, params: &Value) -> Result<Value, Refused> {
    let state = plugin_state(app)?;
    crate::plugins::plugin_data::bus_console(&state, params).map_err(bus_refused)
}

/// `hew.plugin.reload {id}`: asks every window's host to reload a
/// developer-folder plugin through the change event they already reload
/// on. Only windows still open count.
fn cmd_plugin_reload(app: &AppHandle, params: &Value) -> Result<Value, Refused> {
    use crate::plugins::plugins::{self, Ui};
    let state = plugin_state(app)?;
    let open = |label: &str| app.get_webview_window(label).is_some();
    let change = crate::plugins::plugin_data::bus_reload(&state, params, plugins::now_ms(), &open)
        .map_err(bus_refused)?;
    plugins::app_events(app).dev_changed(change);
    Ok(json!({ "status": "reloading" }))
}

/// An unsubscribe answered by window `label`'s session applies to the
/// connection, not to that one session: pass it to the connection's other
/// attached sessions, so an old window stops sending what was unsubscribed.
/// Best effort; a session that does not answer is left as it is.
fn unsubscribe_elsewhere(app: &AppHandle, conn: &ConnRoute, label: &str, line: &str, reply: &str) {
    let Ok(request) = serde_json::from_str::<Value>(line) else {
        return;
    };
    if request.get("method").and_then(Value::as_str) != Some("hew.event.unsubscribe")
        || error_code(reply).is_some()
    {
        return;
    }
    let others: Vec<String> = conn
        .opened
        .iter()
        .filter(|(other, attached)| {
            **attached && other.as_str() != label && app.get_webview_window(other).is_some()
        })
        .map(|(other, _)| other.clone())
        .collect();
    for (n, other) in others.into_iter().enumerate() {
        let frame = json!({
            "jsonrpc": "2.0",
            "id": format!("hew-unsub-{n}"),
            "method": "hew.event.unsubscribe",
            "params": request.get("params").cloned().unwrap_or_else(|| json!({})),
        })
        .to_string();
        if let Ok(other_reply) = send_and_await(app, &other, conn.conn_id, &frame, PROBE_TIMEOUT) {
            crate::live::note_subscriptions(app, conn.conn_id, &other, &frame, &other_reply);
        }
    }
}

// ------------------------------------------------------------- the host arm

/// What the router needs from the running app to answer a shell-answered
/// command, so the decisions in [`host_arm`] and [`envelope_target`] can
/// be tested without one.
trait HostSide {
    /// The window of the document `query` names.
    fn resolve_document(&mut self, query: &str) -> Result<String, Refused>;
    /// Makes sure the connection holds a ready, attached session in `label`.
    fn ensure_session(&mut self, label: &str) -> Result<(), Refused>;
    /// The connection's current window, if it still has one.
    fn current_window(&mut self) -> Option<String>;
    /// A request id of the shell's own, unique on this connection.
    fn next_probe_id(&mut self) -> String;
    /// Sends `line` to `label` on this connection's session and waits for
    /// the reply.
    fn send_and_await(
        &mut self,
        label: &str,
        line: &str,
        timeout: Duration,
    ) -> Result<String, SendError>;
    /// Aborts whatever compound `label` holds for this connection, which is
    /// about to close.
    fn abort(&mut self, label: &str);
    /// Window `label` has gone: forget this connection's session there.
    /// True when it was the connection's current window, which is then
    /// detached.
    fn detach_gone(&mut self, label: &str) -> bool;
    /// Whether any document window is open.
    fn document_window_open(&mut self) -> bool;
    fn run_host_command(
        &mut self,
        method: &'static str,
        params: &Value,
        carried: Option<CarriedGeneration>,
    ) -> Result<Value, Refused>;
}

/// The running app's [`HostSide`], for one connection.
struct AppSide<'a> {
    app: &'a AppHandle,
    conn: &'a mut ConnRoute,
}

impl HostSide for AppSide<'_> {
    fn resolve_document(&mut self, query: &str) -> Result<String, Refused> {
        target_of(self.app, self.conn, Some(query)).map(|(label, _)| label)
    }

    fn ensure_session(&mut self, label: &str) -> Result<(), Refused> {
        ensure_session(self.app, self.conn, label)
    }

    fn current_window(&mut self) -> Option<String> {
        current_window(self.app, self.conn.conn_id)
    }

    fn next_probe_id(&mut self) -> String {
        self.conn.probe_seq += 1;
        format!("hew-probe-{}", self.conn.probe_seq)
    }

    fn send_and_await(
        &mut self,
        label: &str,
        line: &str,
        timeout: Duration,
    ) -> Result<String, SendError> {
        send_and_await(self.app, label, self.conn.conn_id, line, timeout)
    }

    fn abort(&mut self, label: &str) {
        let _ = self.app.emit_to(
            label,
            "hew://api-abort",
            ConnPayload {
                conn_id: self.conn.conn_id,
            },
        );
    }

    fn detach_gone(&mut self, label: &str) -> bool {
        let was_current = {
            let state = self.app.state::<LiveApi>();
            let mut conn_window = state.conn_window.lock().expect("conn_window mutex");
            detach_gone(
                &mut conn_window,
                &mut self.conn.opened,
                self.conn.conn_id,
                label,
            )
        };
        crate::live::clear_window_subscriptions(self.app, self.conn.conn_id, label);
        was_current
    }

    fn document_window_open(&mut self) -> bool {
        front_label(self.app).is_some()
    }

    fn run_host_command(
        &mut self,
        method: &'static str,
        params: &Value,
        carried: Option<CarriedGeneration>,
    ) -> Result<Value, Refused> {
        run_host_command(self.app, self.conn, method, params, carried)
    }
}

/// Forgets connection `conn_id`'s session in window `gone`, and detaches
/// the connection only when `gone` was its current window: a window named
/// for one request going away leaves the attachment as it was. True when
/// it detached.
fn detach_gone(
    conn_window: &mut HashMap<u32, String>,
    opened: &mut HashMap<String, bool>,
    conn_id: u32,
    gone: &str,
) -> bool {
    opened.remove(gone);
    if conn_window.get(&conn_id).map(String::as_str) == Some(gone) {
        conn_window.remove(&conn_id);
        true
    } else {
        false
    }
}

/// The reply to a request whose window closed under it: §4.2's `-32002`
/// when it was the connection's current window, else `unknown_document`
/// naming `method`, the answer the request gets if it is sent again.
fn window_gone_reply(id: &Value, method: &str, was_current: bool) -> String {
    if was_current {
        error_reply(id, NO_DOCUMENT, "the attached document's window closed")
    } else {
        refusal_reply(
            id,
            method,
            "unknown_document",
            "That document's window has closed.",
            json!({}),
        )
    }
}

/// The window a request goes to: the envelope's `document` (with a ready
/// session there), else the connection's current window. `Err` is the
/// client's reply, a refusal naming `method` or `-32002`.
fn envelope_target<S: HostSide>(
    side: &mut S,
    id: &Value,
    method: &str,
    document: Option<&str>,
) -> Result<String, String> {
    let refused = |r: Refused| refusal_reply(id, method, r.name, &r.explanation, r.detail);
    match document {
        Some(query) => {
            let label = side.resolve_document(query).map_err(refused)?;
            side.ensure_session(&label).map_err(refused)?;
            Ok(label)
        }
        None => side
            .current_window()
            .ok_or_else(|| error_reply(id, NO_DOCUMENT, "no document attached")),
    }
}

/// The frame that asks a window whether its document is still at
/// `expect_generation`: an envelope with no commands, which the dispatcher
/// answers `generation_moved` when stale and otherwise refuses for what it
/// checks afterwards, with nothing run.
fn probe_frame(probe_id: &str, expect_generation: u64) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": probe_id,
        "method": "hew.doc.transact",
        "params": { "expect_generation": expect_generation, "commands": [] },
    })
    .to_string()
}

/// What the probe's reply means.
#[derive(Debug, PartialEq)]
enum ProbeVerdict {
    /// The generation check passed: run the command.
    Proceed,
    /// The client's reply, as it stands.
    Answer(String),
}

/// Reads the probe's reply. `-32602` and `-32002` under the probe's own id
/// come after the dispatcher's generation check, so it passed; anything
/// else (`generation_moved` included) is the client's reply, with the
/// client's id in place of the probe's and nothing else changed.
fn probe_verdict(reply: &str, probe_id: &str, client_id: &Value) -> ProbeVerdict {
    let Ok(mut value) = serde_json::from_str::<Value>(reply) else {
        return ProbeVerdict::Answer(reply.to_string());
    };
    let ours = value.get("id").and_then(Value::as_str) == Some(probe_id);
    let code = value.pointer("/error/code").and_then(Value::as_i64);
    if ours && matches!(code, Some(INVALID_PARAMS | NO_DOCUMENT)) {
        return ProbeVerdict::Proceed;
    }
    if let Some(object) = value.as_object_mut() {
        object.insert("id".into(), client_id.clone());
    }
    ProbeVerdict::Answer(value.to_string())
}

/// Answers a shell-answered command (`routed` is [`Routed::Host`]): the
/// `hello` check, then the envelope's `expect_generation` probe, then the
/// command. `line` is the client's frame as it arrived.
fn host_arm<S: HostSide>(side: &mut S, hello_done: bool, line: &str, routed: Routed) -> Outcome {
    let Routed::Host {
        id,
        method,
        params,
        wrapped,
        label,
        expect_generation,
    } = routed
    else {
        unreachable!("host_arm answers a Host frame");
    };
    if !hello_done {
        return Outcome::Reply(error_reply(&id, NOT_READY, "hew.meta.hello first"));
    }
    let mut carried = None;
    if let Some(expected) = expect_generation {
        // The generation is the envelope document's (HEW_API.md §6.5): the
        // envelope's `document`, else the current window, as a forward of
        // the same frame would reach.
        let document = serde_json::from_str::<Value>(line).ok().and_then(|v| {
            v.get("document")
                .and_then(Value::as_str)
                .map(str::to_string)
        });
        let target = match envelope_target(side, &id, "hew.doc.transact", document.as_deref()) {
            Ok(target) => target,
            Err(reply) => return Outcome::Reply(reply),
        };
        let probe_id = side.next_probe_id();
        match side.send_and_await(&target, &probe_frame(&probe_id, expected), REPLY_TIMEOUT) {
            Ok(reply) => match probe_verdict(&reply, &probe_id, &id) {
                ProbeVerdict::Proceed => {}
                ProbeVerdict::Answer(reply) => return Outcome::Reply(reply),
            },
            Err(SendError::Timeout) => {
                // Replies are matched per connection, so a late probe reply
                // could answer a later request: close, as a forward does.
                side.abort(&target);
                return Outcome::ReplyThenClose(crate::live::synthesize_timeout_reply(line));
            }
            Err(SendError::WindowGone) => {
                let was_current = side.detach_gone(&target) || document.is_none();
                return Outcome::Reply(window_gone_reply(&id, "hew.doc.transact", was_current));
            }
        }
        // The window compares again just before it acts, for the commands
        // whose operation writes, replaces or closes the document.
        if matches!(method, "hew.doc.save" | "hew.doc.revert" | "hew.doc.close") {
            carried = Some(CarriedGeneration {
                window: target,
                expect_generation: expected,
            });
        }
    }
    // These two ask a document window's page to do something. With none open
    // there is nothing to ask (a connection made while one was).
    if matches!(method, "hew.plugin.dev" | "hew.plugin.reload") && !side.document_window_open() {
        return Outcome::Reply(error_reply(&id, NO_DOCUMENT, "no document attached"));
    }
    match side.run_host_command(method, &params, carried) {
        Ok(result) => Outcome::Reply(command_reply(
            &id,
            method,
            wrapped,
            label.as_deref(),
            result,
        )),
        // An invalid-params refusal is protocol-level (-32602), not a
        // typed refusal — mirror the dispatcher's own classes, and its
        // naming of the envelope's command.
        Err(r)
            if r.name == "invalid_params"
                || r.name == "invalid_path"
                || r.name == "invalid_focus" =>
        {
            let message = if wrapped {
                format!("command 0: {}", r.explanation)
            } else {
                r.explanation
            };
            Outcome::Reply(error_reply(&id, INVALID_PARAMS, &message))
        }
        // The window's own recheck: answered as the probe's refusal is.
        Err(r) if r.name == "generation_moved" => Outcome::Reply(refusal_reply(
            &id,
            "hew.doc.transact",
            r.name,
            &r.explanation,
            r.detail,
        )),
        Err(r) => Outcome::Reply(refusal_reply(&id, method, r.name, &r.explanation, r.detail)),
    }
}

// ------------------------------------------------------------------ entry point

/// Handles one sanitized client frame for `conn` and says what the
/// transport should do next. This is the single place a frame is routed;
/// both socket transports call it.
pub(crate) fn handle_frame(app: &AppHandle, conn: &mut ConnRoute, line: &str) -> Outcome {
    let mut routed = classify(line);
    // `hew.doc.save` is the shell's only when the app can do the save
    // itself (a path was given, or the document already has a file); an
    // unsaved document with no path falls through to the dispatcher, which
    // hands the bytes back for the client to write. `hew.doc.revert` is the
    // shell's only for a document that has a file; one without falls
    // through to the dispatcher, which refuses `nothing_to_revert`. This
    // comes before anything the host arm does, its generation probe too.
    if let Routed::Host {
        method: method @ ("hew.doc.save" | "hew.doc.revert"),
        params,
        ..
    } = &routed
    {
        let app_side = if *method == "hew.doc.save" {
            save_is_app_side(app, conn, params)
        } else {
            revert_is_app_side(app, conn, params)
        };
        if !app_side {
            routed = classify_skipping(line, Some(*method));
        }
    }
    match routed {
        Routed::Drop => Outcome::NoReply,
        host @ Routed::Host { .. } => {
            let hello_done = conn.hello.is_some();
            host_arm(&mut AppSide { app, conn }, hello_done, line, host)
        }
        Routed::Forward {
            line,
            document,
            needs_reply,
            is_hello,
            method,
        } => {
            // Remember the (sanitized) hello for session replay.
            if is_hello && conn.hello.is_none() {
                conn.hello = Some(line.clone());
            }
            let id = serde_json::from_str::<Value>(&line)
                .ok()
                .and_then(|v| v.get("id").cloned())
                .unwrap_or(Value::Null);
            let target = envelope_target(
                &mut AppSide { app, conn },
                &id,
                &method,
                document.as_deref(),
            );
            let label = match target {
                Ok(label) => label,
                Err(reply) => {
                    return if needs_reply {
                        Outcome::Reply(reply)
                    } else {
                        Outcome::NoReply
                    };
                }
            };
            if !needs_reply {
                return if send_notification(app, &label, conn.conn_id, &line) {
                    Outcome::NoReply
                } else {
                    Outcome::Close
                };
            }
            // The client's first frame, its hello, can arrive before the
            // accept-time window is up (the socket is listening before any
            // webview is): it waits for the window rather than being lost.
            let answer = if is_hello && !conn.greeted {
                hello_window(app, conn, &label, &line, true)
            } else {
                send_and_await(app, &label, conn.conn_id, &line, REPLY_TIMEOUT)
            };
            match answer {
                Ok(reply) => {
                    if is_hello {
                        conn.greeted = true;
                        let docs = documents_for(app, conn);
                        Outcome::Reply(patch_hello_documents(&reply, &docs))
                    } else {
                        crate::live::note_subscriptions(app, conn.conn_id, &label, &line, &reply);
                        unsubscribe_elsewhere(app, conn, &label, &line, &reply);
                        Outcome::Reply(reply)
                    }
                }
                Err(SendError::Timeout) => {
                    // The connection closes: abort whatever compound the
                    // window holds for its forward, so the document is
                    // not left held.
                    AppSide { app, conn }.abort(&label);
                    Outcome::ReplyThenClose(crate::live::synthesize_timeout_reply(&line))
                }
                Err(SendError::WindowGone) => {
                    // The window closed mid-request: forget it, and keep
                    // the connection for a re-attach. A frame with no
                    // `document` went to the current window, so it answers
                    // §4.2's -32002 even when that window's attachment was
                    // already dropped elsewhere.
                    let was_current =
                        AppSide { app, conn }.detach_gone(&label) || document.is_none();
                    Outcome::Reply(window_gone_reply(&id, &method, was_current))
                }
            }
        }
    }
}

/// Internal-fault reply helper kept for the transport's unreachable arms.
#[allow(dead_code)]
pub(crate) fn internal_fault(id: &Value, message: &str) -> String {
    error_reply(id, INTERNAL_FAULT, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_attach_that_times_out_reports_the_last_known_counts_or_zeros() {
        let timeout = || {
            Err(OpError {
                refusal: "window_not_ready".into(),
                message: "The window did not answer in time.".into(),
                detail: json!({}),
            })
        };
        let kept = json!({"groups_untangled": 1, "items_in_two_groups": 4});
        assert_eq!(attach_load_notes(timeout(), Some(&kept)), kept);
        assert_eq!(
            attach_load_notes(timeout(), None),
            json!({"groups_untangled": 0, "items_in_two_groups": 0})
        );
        let answered =
            json!({"ok": true, "loadNotes": {"groups_untangled": 2, "items_in_two_groups": 0}});
        assert_eq!(
            attach_load_notes(Ok(answered), Some(&kept)),
            json!({"groups_untangled": 2, "items_in_two_groups": 0})
        );
    }

    #[test]
    fn save_result_carries_what_the_window_said_the_file_could_not_hold() {
        assert_eq!(save_result(&json!({"ok": true})), json!({}));
        assert_eq!(
            save_result(&json!({"ok": true, "simplified": ["a"], "writer_notes": []})),
            json!({"simplified": ["a"], "writer_notes": []})
        );
    }

    #[test]
    fn open_load_notes_come_from_the_window_reply_and_default_to_zeros() {
        let zeros = json!({"groups_untangled": 0, "items_in_two_groups": 0});
        assert_eq!(load_notes_of(&json!({"ok": true})), zeros);
        assert_eq!(load_notes_of(&Value::Null), zeros);
        assert_eq!(
            load_notes_of(&json!({
                "ok": true,
                "loadNotes": {"groups_untangled": 2, "items_in_two_groups": 3, "extra": 1}
            })),
            json!({"groups_untangled": 2, "items_in_two_groups": 3})
        );
        assert_eq!(
            load_notes_of(&json!({"ok": true, "loadNotes": {"groups_untangled": -1}})),
            zeros
        );
    }

    fn facts(label: &str, title: &str, path: Option<&str>) -> WindowFacts {
        WindowFacts {
            label: label.into(),
            title: title.into(),
            path: path.map(str::to_string),
        }
    }

    #[test]
    fn a_title_names_the_opened_file_with_or_without_its_extension() {
        // A file bound to its window is titled with its name; one that
        // opened only in part (not bound) with its name less the extension.
        assert!(names_opened_file("cut.skp — Hew", "/m/cut.skp", "Untitled"));
        assert!(names_opened_file("cut — Hew", "/m/cut.skp", "Untitled"));
        assert!(names_opened_file("Hew — cut", "/m/cut.skp", "Untitled"));
        assert!(names_opened_file(
            "my cut — Hew",
            "/m/my cut.skp",
            "Untitled"
        ));
        assert!(!names_opened_file(
            "Untitled — Hew",
            "/m/cut.skp",
            "Untitled"
        ));
        assert!(!names_opened_file("cutter — Hew", "/m/cut.skp", "Untitled"));
        assert!(!names_opened_file("precut — Hew", "/m/cut.skp", "Untitled"));
        assert!(!names_opened_file(
            "cut-old — Hew",
            "/m/cut.skp",
            "Untitled"
        ));
    }

    #[test]
    fn a_new_windows_first_title_never_names_a_file_of_that_name() {
        // Before the load the window is titled "Hew", then "Untitled" (the
        // " — Hew" suffix stripped), or the preview build's unstripped
        // forms: none of them names Untitled.skp or Hew.hew yet.
        for title in [
            "Hew",
            "Untitled",
            "Untitled — Hew · Preview",
            "Hew · Preview",
        ] {
            for path in [
                "/m/Untitled.skp",
                "/m/Untitled.hew",
                "/m/Hew.skp",
                "/m/Hew.hew",
            ] {
                assert!(
                    !names_opened_file(title, path, ""),
                    "{title:?} named {path}"
                );
            }
        }
        // Once loaded, the file's full name still does.
        assert!(names_opened_file(
            "Untitled.skp",
            "/m/Untitled.skp",
            "Untitled"
        ));
        assert!(names_opened_file("Hew.hew", "/m/Hew.hew", "Untitled"));
        // A first title in another language is the one the window had
        // before the load.
        assert!(!names_opened_file(
            "Unbenannt",
            "/m/Unbenannt.skp",
            "Unbenannt"
        ));
        assert!(names_opened_file("Unbenannt", "/m/Unbenannt.skp", "Hew"));
    }

    #[test]
    fn document_ids_are_stable_per_window_and_never_reused() {
        let mut state = DocState::default();
        let a = build_documents(
            &mut state,
            &[
                facts("main", "House", None),
                facts("main-2", "Untitled", None),
            ],
            Some("main"),
            Some("main-2"),
        );
        assert_eq!(a[0]["id"], "doc_1");
        assert_eq!(a[1]["id"], "doc_2");
        assert_eq!(a[0]["front"], true);
        assert_eq!(a[1]["attached"], true);
        // `main` closes, a new window arrives: the freed id is NOT recycled.
        let b = build_documents(
            &mut state,
            &[
                facts("main-2", "Untitled", None),
                facts("main-3", "Scratch", None),
            ],
            None,
            None,
        );
        assert_eq!(b[0]["id"], "doc_2");
        assert_eq!(b[1]["id"], "doc_3");
    }

    /// The literal table here agrees with `crates/api`'s: `hew`, `skp`, then
    /// the 21 versions by public number, newest first. Header numbers
    /// (`skp14`, `skp21`) are not formats.
    #[test]
    fn doc_format_names_are_the_23_public_names_in_order() {
        let names = doc_format_names();
        let mut expected = vec!["hew".to_string(), "skp".to_string()];
        expected.extend((2013..=2027).rev().map(|y| format!("skp{y}")));
        expected.extend((3..=8).rev().map(|n| format!("skp{n}")));
        assert_eq!(names, expected);
        assert_eq!(names.len(), 23);
        for ok in [
            "hew", "skp", "skp2027", "skp2021", "skp2013", "skp8", "skp3",
        ] {
            assert!(is_doc_format(ok), "{ok}");
        }
        for bad in [
            "skp14", "skp21", "skp2028", "skp2012", "skp9", "skp12", "skp03", "SKP", "", "obj",
        ] {
            assert!(!is_doc_format(bad), "{bad:?}");
        }
    }

    /// `compat` is deprecated: bare `skp` and the container years take it,
    /// `hew` and the versions before SketchUp 2021 refuse it.
    #[test]
    fn compat_belongs_to_skp_and_the_container_years() {
        for ok in ["skp", "skp2021", "skp2023", "skp2026", "skp2027"] {
            assert!(format_takes_compat(ok), "{ok}");
        }
        for bad in [
            "hew", "skp2020", "skp2017", "skp2013", "skp8", "skp3", "skp2028", "",
        ] {
            assert!(!format_takes_compat(bad), "{bad:?}");
        }
    }

    #[test]
    fn the_unsaved_mark_is_not_part_of_the_title() {
        assert_eq!(strip_dirty_mark("• House"), "House");
        assert_eq!(strip_dirty_mark("House"), "House");
        assert_eq!(strip_dirty_mark("A • B"), "A • B");
    }

    #[test]
    fn an_unsaved_changes_refusal_reports_the_document_dirty() {
        let stale = json!({ "id": "doc_1", "dirty": false });
        assert_eq!(
            refusal_entry(stale.clone(), "unsaved_changes")["dirty"],
            true
        );
        // Other refusals leave the entry as the shell knew it.
        assert_eq!(refusal_entry(stale, "window_not_ready")["dirty"], false);
    }

    #[test]
    fn refusal_name_maps_keep_what_a_command_can_pass_on() {
        let names: [fn(&str) -> &'static str; 3] =
            [save_refusal_name, revert_refusal_name, close_refusal_name];
        for name in names {
            let e = op_error(&json!({ "ok": false, "refusal": "document_busy" }));
            assert_eq!(name(&e.refusal), "document_busy");
            assert_eq!(name("unknown_document"), "unknown_document");
        }
        // What a command cannot pass on stays its own failure.
        assert_eq!(save_refusal_name("window_not_ready"), "save_failed");
        assert_eq!(revert_refusal_name("window_not_ready"), "load_failed");
        assert_eq!(close_refusal_name("something_else"), "window_not_ready");
        assert_eq!(save_refusal_name("format_mismatch"), "format_mismatch");
        assert_eq!(
            revert_refusal_name("nothing_to_revert"),
            "nothing_to_revert"
        );
        assert_eq!(close_refusal_name("unsaved_changes"), "unsaved_changes");
    }

    #[test]
    fn documents_carry_dirty_path_and_label() {
        let mut state = DocState::default();
        state.set_dirty("main", true);
        state.labels.insert("main".into(), "scratch-a".into());
        let docs = build_documents(
            &mut state,
            &[facts("main", "House", Some("/m/house.hew"))],
            None,
            None,
        );
        assert_eq!(docs[0]["dirty"], true);
        assert_eq!(docs[0]["path"], "/m/house.hew");
        assert_eq!(docs[0]["label"], "scratch-a");
    }

    #[test]
    fn documents_carry_the_reported_document_id() {
        let mut state = DocState::default();
        let windows = [facts("main", "House", None), facts("main-2", "B", None)];
        let docs = build_documents(&mut state, &windows, None, None);
        assert_eq!(docs[0]["document_id"], Value::Null, "none reported yet");
        let id = "3f2c9107-5ed4-40a8-806b-1ec297405d83";
        state.set_document_id("main", Some(id.into()));
        let docs = build_documents(&mut state, &windows, None, None);
        assert_eq!(docs[0]["document_id"], id);
        assert_eq!(docs[1]["document_id"], Value::Null);
        state.set_document_id("main", None);
        let docs = build_documents(&mut state, &windows, None, None);
        assert_eq!(docs[0]["document_id"], Value::Null);
    }

    #[test]
    fn resolve_prefers_id_then_path_label_title_and_refuses_ambiguity() {
        let docs = vec![
            json!({"id":"doc_1","title":"Untitled","path":null,"label":"a"}),
            json!({"id":"doc_2","title":"Untitled","path":"/m/x.hew"}),
            json!({"id":"doc_3","title":"House","path":null}),
        ];
        assert_eq!(resolve(&docs, "doc_3").unwrap()["id"], "doc_3");
        assert_eq!(resolve(&docs, "/m/x.hew").unwrap()["id"], "doc_2");
        assert_eq!(resolve(&docs, "a").unwrap()["id"], "doc_1");
        assert_eq!(resolve(&docs, "House").unwrap()["id"], "doc_3");
        assert_eq!(
            resolve(&docs, "Untitled").unwrap_err().name,
            "ambiguous_document"
        );
        assert_eq!(resolve(&docs, "nope").unwrap_err().name, "unknown_document");
    }

    #[test]
    fn host_commands_are_recognized_bare_and_as_a_sole_transact_command() {
        let bare = classify(
            r#"{"jsonrpc":"2.0","id":1,"method":"hew.doc.attach","params":{"document":"doc_2"}}"#,
        );
        assert_eq!(
            bare,
            Routed::Host {
                id: json!(1),
                method: "hew.doc.attach",
                params: json!({"document":"doc_2"}),
                wrapped: false,
                label: None,
                expect_generation: None,
            }
        );
        let wrapped = classify(
            r#"{"jsonrpc":"2.0","id":"t","method":"hew.doc.transact","params":{"commands":[{"method":"hew.doc.new","params":{"focus":"front"}}]}}"#,
        );
        assert_eq!(
            wrapped,
            Routed::Host {
                id: json!("t"),
                method: "hew.doc.new",
                params: json!({"focus":"front"}),
                wrapped: true,
                label: None,
                expect_generation: None,
            }
        );
    }

    #[test]
    fn the_plugin_commands_are_the_shells_in_every_build() {
        for method in ["hew.plugin.list", "hew.plugin.dev"] {
            let bare = classify(&format!(
                r#"{{"jsonrpc":"2.0","id":1,"method":"{method}","params":{{"path":"/x"}}}}"#
            ));
            let wrapped = classify(&format!(
                r#"{{"jsonrpc":"2.0","id":2,"method":"hew.doc.transact","params":{{"commands":[{{"method":"{method}","params":{{}}}}]}}}}"#
            ));
            assert!(
                matches!(bare, Routed::Host { method: m, wrapped: false, .. } if m == method),
                "{method}: {bare:?}"
            );
            assert!(
                matches!(wrapped, Routed::Host { method: m, wrapped: true, .. } if m == method),
                "{method}: {wrapped:?}"
            );
        }
        // A rehearsal is never the shell's: the dispatcher refuses it
        // (`dry_run_host_command`) before anything is recorded or shown.
        let rehearsal = classify(
            r#"{"jsonrpc":"2.0","id":3,"method":"hew.doc.transact","params":{"dry_run":true,"commands":[{"method":"hew.plugin.dev","params":{"path":"/x"}}]}}"#,
        );
        assert!(matches!(rehearsal, Routed::Forward { .. }), "{rehearsal:?}");
        let real = classify(
            r#"{"jsonrpc":"2.0","id":4,"method":"hew.doc.transact","params":{"commands":[{"method":"hew.doc.new","params":{}}]}}"#,
        );
        assert!(matches!(real, Routed::Host { .. }), "{real:?}");
    }

    /// Every command the shell answers, in this build.
    fn shell_answered() -> Vec<&'static str> {
        HOST_METHODS
            .iter()
            .chain(PLUGIN_HOST_METHODS)
            .copied()
            .collect()
    }

    /// A rehearsal of a command the shell answers (§6.6) never reaches
    /// `run_host_command`: as the sole command of a dry run, whatever
    /// the command and whether or not the envelope names a document, it
    /// is forwarded to the document's dispatcher, which refuses it
    /// `dry_run_host_command` (`-32602` for `hew.doc.attach`) with
    /// nothing saved, reverted, opened, closed, focused or attached. The
    /// envelope's `document` is the forward's target, as for any forward.
    #[test]
    fn a_dry_run_of_a_shell_answered_command_is_forwarded_never_answered() {
        for method in shell_answered() {
            let command = format!(r#"{{"method":"{method}","params":{{"path":"/m/a.hew"}}}}"#);
            for (label, line) in [
                (
                    "sole",
                    format!(
                        r#"{{"jsonrpc":"2.0","id":1,"method":"hew.doc.transact","params":{{"dry_run":true,"commands":[{command}]}}}}"#
                    ),
                ),
                (
                    "addressed",
                    format!(
                        r#"{{"jsonrpc":"2.0","id":2,"method":"hew.doc.transact","params":{{"dry_run":true,"label":"x","commands":[{command}]}},"document":"doc_2"}}"#
                    ),
                ),
                (
                    "beside an edit",
                    format!(
                        r#"{{"jsonrpc":"2.0","id":3,"method":"hew.doc.transact","params":{{"dry_run":true,"commands":[{{"method":"hew.query.scene"}},{command}]}}}}"#
                    ),
                ),
            ] {
                match classify(&line) {
                    Routed::Forward {
                        line: forwarded,
                        document,
                        needs_reply,
                        ..
                    } => {
                        assert!(needs_reply, "{method} {label}");
                        let forwarded: Value = serde_json::from_str(&forwarded).unwrap();
                        assert_eq!(forwarded["method"], "hew.doc.transact", "{method} {label}");
                        assert_eq!(forwarded["params"]["dry_run"], true, "{method} {label}");
                        assert_eq!(
                            forwarded["params"]["commands"][0]["method"]
                                .as_str()
                                .map(|m| m == method || m == "hew.query.scene"),
                            Some(true),
                            "{method} {label}"
                        );
                        assert_eq!(document.is_some(), label == "addressed", "{method} {label}");
                        assert!(forwarded.get("document").is_none(), "{method} {label}");
                    }
                    other => panic!("{method} {label}: answered by the shell: {other:?}"),
                }
            }
            // A notification rehearsal is forwarded too (the dispatcher
            // drops it), never dropped as a shell-answered one.
            let note = format!(
                r#"{{"jsonrpc":"2.0","method":"hew.doc.transact","params":{{"dry_run":true,"commands":[{command}]}}}}"#
            );
            assert!(
                matches!(
                    classify(&note),
                    Routed::Forward {
                        needs_reply: false,
                        ..
                    }
                ),
                "{method}"
            );
        }
    }

    /// The dispatcher reads `dry_run` as a boolean and answers any other
    /// value `-32602`. The shell must not read a malformed one as `false`
    /// and run the command for real: only an explicit `false` (or none)
    /// leaves the command the shell's.
    #[test]
    fn only_a_dry_run_of_false_leaves_a_shell_answered_command_the_shells() {
        for method in shell_answered() {
            for value in [r#"true"#, r#""true""#, "1", "0", "null", "{}", "[]"] {
                let line = format!(
                    r#"{{"jsonrpc":"2.0","id":1,"method":"hew.doc.transact","params":{{"dry_run":{value},"commands":[{{"method":"{method}"}}]}}}}"#
                );
                assert!(
                    matches!(classify(&line), Routed::Forward { .. }),
                    "{method} dry_run {value}"
                );
            }
            for params in [r#""dry_run":false,"#, ""] {
                let line = format!(
                    r#"{{"jsonrpc":"2.0","id":1,"method":"hew.doc.transact","params":{{{params}"commands":[{{"method":"{method}"}}]}}}}"#
                );
                assert!(
                    matches!(classify(&line), Routed::Host { method: m, wrapped: true, .. } if m == method),
                    "{method} {params}"
                );
            }
        }
    }

    /// The dispatcher refuses a frame that repeats an envelope member
    /// (its derived parse), where a parse into a `Value` keeps the last
    /// one. Such a frame is forwarded byte for byte for that refusal and
    /// never answered by the shell: a rehearsal hidden in the first
    /// `params` must not become a real save read from the last.
    #[test]
    fn a_frame_that_repeats_an_envelope_member_is_forwarded_untouched() {
        let save = r#"{"method":"hew.doc.save","params":{"path":"/m/a.hew"}}"#;
        for line in [
            format!(
                r#"{{"jsonrpc":"2.0","id":1,"method":"hew.doc.transact","params":{{"dry_run":true,"commands":[{save}]}},"params":{{"commands":[{save}]}}}}"#
            ),
            r#"{"jsonrpc":"2.0","id":2,"method":"hew.query.scene","method":"hew.doc.save","params":{"path":"/m/a.hew"}}"#
            .to_string(),
            r#"{"jsonrpc":"2.0","id":3,"id":4,"method":"hew.doc.save","params":{"path":"/m/a.hew"}}"#
            .to_string(),
            r#"{"jsonrpc":"2.0","jsonrpc":"2.0","id":5,"method":"hew.doc.save","params":{}}"#
            .to_string(),
            r#"{"jsonrpc":"2.0","id":6,"method":"hew.doc.close","params":{},"document":"doc_1","document":"doc_2"}"#
            .to_string(),
            // A repeat whose name is escaped is still that member.
            r#"{"jsonrpc":"2.0","id":7,"method":"hew.doc.save","par\u0061ms":{},"params":{}}"#
            .to_string(),
        ] {
            assert!(repeats_an_envelope_member(&line), "{line}");
            assert!(
                matches!(
                    classify(&line),
                    Routed::Forward {
                        line: forwarded,
                        document: None,
                        needs_reply: true,
                        is_hello: false,
                        ..
                    } if forwarded == line
                ),
                "{line}"
            );
        }
        // A repeat inside `params` is read the same way by both sides
        // (each keeps the last), so it is classified as before: the last
        // `dry_run` decides.
        let inner = |first: bool, last: bool| {
            format!(
                r#"{{"jsonrpc":"2.0","id":1,"method":"hew.doc.transact","params":{{"dry_run":{first},"dry_run":{last},"commands":[{save}]}}}}"#
            )
        };
        assert!(!repeats_an_envelope_member(&inner(true, false)));
        assert!(matches!(
            classify(&inner(false, true)),
            Routed::Forward { .. }
        ));
        assert!(matches!(
            classify(&inner(true, false)),
            Routed::Host {
                method: "hew.doc.save",
                ..
            }
        ));
        // Repeats of other members, and frames that are not objects, are
        // not the dispatcher's parse error.
        assert!(!repeats_an_envelope_member(
            r#"{"jsonrpc":"2.0","id":1,"method":"hew.query.scene","x":1,"x":2}"#
        ));
        assert!(!repeats_an_envelope_member("[1,2]"));
        assert!(!repeats_an_envelope_member("{not json"));
        // Control: an ordinary save is still the shell's.
        assert!(matches!(
            classify(
                r#"{"jsonrpc":"2.0","id":9,"method":"hew.doc.save","params":{"path":"/m/a.hew"}}"#
            ),
            Routed::Host {
                method: "hew.doc.save",
                wrapped: false,
                ..
            }
        ));
    }

    #[test]
    fn the_activity_console_and_reload_commands_are_the_shells_in_every_build() {
        for method in [
            "hew.plugin.activity",
            "hew.plugin.console",
            "hew.plugin.reload",
        ] {
            let bare = classify(&format!(
                r#"{{"jsonrpc":"2.0","id":1,"method":"{method}","params":{{"id":"com.example.a"}}}}"#
            ));
            assert!(
                matches!(bare, Routed::Host { method: m, .. } if m == method),
                "{method}: {bare:?}"
            );
        }
    }

    #[test]
    fn an_envelope_document_becomes_the_default_target_of_close_focus_and_attach() {
        // Bare and transact-wrapped (the shape MCP sends): the envelope's
        // `document` must reach the command, or `hew.doc.close` with
        // `discard` would close the connection's CURRENT document instead.
        let bare = classify(
            r#"{"jsonrpc":"2.0","id":1,"method":"hew.doc.close","params":{"discard":true},"document":"doc_2"}"#,
        );
        assert_eq!(
            bare,
            Routed::Host {
                id: json!(1),
                method: "hew.doc.close",
                params: json!({"discard":true,"document":"doc_2"}),
                wrapped: false,
                label: None,
                expect_generation: None,
            }
        );
        let wrapped = classify(
            r#"{"jsonrpc":"2.0","id":2,"method":"hew.doc.transact","params":{"commands":[{"method":"hew.doc.focus"}]},"document":"doc_3"}"#,
        );
        assert_eq!(
            wrapped,
            Routed::Host {
                id: json!(2),
                method: "hew.doc.focus",
                params: json!({"document":"doc_3"}),
                wrapped: true,
                label: None,
                expect_generation: None,
            }
        );
        // An explicit param wins over the envelope.
        let both = classify(
            r#"{"jsonrpc":"2.0","id":3,"method":"hew.doc.close","params":{"document":"doc_1"},"document":"doc_2"}"#,
        );
        match both {
            Routed::Host { params, .. } => assert_eq!(params["document"], "doc_1"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn save_is_a_shell_command_until_the_router_decides_the_app_cannot_do_it() {
        let line = r#"{"jsonrpc":"2.0","id":1,"method":"hew.doc.save","params":{"path":"/m/a.hew","copy":true},"document":"doc_2"}"#;
        match classify(line) {
            Routed::Host { method, params, .. } => {
                assert_eq!(method, "hew.doc.save");
                assert_eq!(params["copy"], true);
                assert_eq!(
                    params["document"], "doc_2",
                    "envelope document is the target"
                );
            }
            other => panic!("{other:?}"),
        }
        // A bare save with nothing to save to falls through to the webview's
        // dispatcher (which hands the bytes back), envelope document stripped.
        match classify_skipping(line, Some("hew.doc.save")) {
            Routed::Forward { document, line, .. } => {
                assert_eq!(document.as_deref(), Some("doc_2"));
                assert!(!line.contains("\"document\""));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn revert_is_a_shell_command_addressed_like_save() {
        let line =
            r#"{"jsonrpc":"2.0","id":1,"method":"hew.doc.revert","params":{},"document":"doc_2"}"#;
        match classify(line) {
            Routed::Host { method, params, .. } => {
                assert_eq!(method, "hew.doc.revert");
                assert_eq!(params["document"], "doc_2");
            }
            other => panic!("{other:?}"),
        }
        // A document with no file falls through to the dispatcher.
        match classify_skipping(line, Some("hew.doc.revert")) {
            Routed::Forward { document, .. } => assert_eq!(document.as_deref(), Some("doc_2")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_transact_with_other_commands_is_forwarded_whole() {
        let two = r#"{"jsonrpc":"2.0","id":1,"method":"hew.doc.transact","params":{"commands":[{"method":"hew.doc.new"},{"method":"hew.sketch.draw_rect"}]}}"#;
        assert!(matches!(classify(two), Routed::Forward { .. }));
    }

    #[test]
    fn host_command_notifications_are_dropped() {
        assert_eq!(
            classify(r#"{"jsonrpc":"2.0","method":"hew.doc.close","params":{}}"#),
            Routed::Drop
        );
        assert_eq!(
            classify(r#"{"jsonrpc":"2.0","id":null,"method":"hew.doc.close","params":{}}"#),
            Routed::Drop
        );
    }

    #[test]
    fn the_envelope_document_member_is_stripped_and_extracted() {
        let routed = classify(
            r#"{"jsonrpc":"2.0","id":4,"method":"hew.query.scene","params":{},"document":"doc_2"}"#,
        );
        let Routed::Forward {
            line,
            document,
            needs_reply,
            is_hello,
            ..
        } = routed
        else {
            panic!("should forward");
        };
        assert_eq!(document.as_deref(), Some("doc_2"));
        assert!(needs_reply && !is_hello);
        assert!(!line.contains("document"));
        assert!(line.contains("hew.query.scene"));
    }

    #[test]
    fn plain_frames_forward_untouched_and_garbage_is_forwarded_for_a_parse_error() {
        let plain = r#"{"jsonrpc":"2.0","id":1,"method":"hew.query.scene"}"#;
        match classify(plain) {
            Routed::Forward { line, document, .. } => {
                assert_eq!(line, plain);
                assert_eq!(document, None);
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            classify("{nope"),
            Routed::Forward {
                needs_reply: true,
                ..
            }
        ));
    }

    #[test]
    fn hello_is_marked_and_its_documents_are_patched() {
        match classify(
            r#"{"jsonrpc":"2.0","id":0,"method":"hew.meta.hello","params":{"protocol":1}}"#,
        ) {
            Routed::Forward { is_hello, .. } => assert!(is_hello),
            other => panic!("{other:?}"),
        }
        let reply = r#"{"jsonrpc":"2.0","id":0,"result":{"protocol":1,"documents":[]}}"#;
        let patched = patch_hello_documents(reply, &[json!({"id":"doc_1"})]);
        let v: Value = serde_json::from_str(&patched).unwrap();
        assert_eq!(v["result"]["documents"][0]["id"], "doc_1");
        // An error reply has no documents to patch and is left alone.
        let err = r#"{"jsonrpc":"2.0","id":0,"error":{"code":-32602,"message":"x"}}"#;
        assert_eq!(patch_hello_documents(err, &[]), err);
    }

    #[test]
    fn transact_wrapping_matches_the_dispatchers_shape() {
        let r: Value = serde_json::from_str(&command_reply(
            &json!(1),
            "hew.doc.focus",
            true,
            None,
            json!({"a":1}),
        ))
        .unwrap();
        assert_eq!(r["result"]["results"][0]["a"], 1);
        assert_eq!(r["result"]["label"], "hew.doc.focus");
        let r: Value = serde_json::from_str(&command_reply(
            &json!(1),
            "hew.doc.focus",
            false,
            None,
            json!({"a":1}),
        ))
        .unwrap();
        assert_eq!(r["result"]["a"], 1);
    }

    #[test]
    fn refusal_replies_use_the_canonical_error_data_shape() {
        let r: Value = serde_json::from_str(&refusal_reply(
            &json!(9),
            "hew.doc.close",
            "unsaved_changes",
            "why",
            json!({"k":1}),
        ))
        .unwrap();
        assert_eq!(r["error"]["code"], -32000);
        assert_eq!(r["error"]["data"]["refusal"], "unsaved_changes");
        assert_eq!(r["error"]["data"]["failed_method"], "hew.doc.close");
        assert_eq!(r["error"]["data"]["failed_index"], 0);
        assert_eq!(r["error"]["data"]["detail"]["k"], 1);
    }

    // ------------------------------------------- the envelope of a lone command

    /// A `hew.doc.transact` whose one command is `method`. `members` are
    /// more members of its params.
    fn enveloped(method: &str, members: Value) -> String {
        enveloped_command(json!({ "method": method, "params": {} }), members)
    }

    fn enveloped_command(command: Value, members: Value) -> String {
        let mut params = json!({ "commands": [command] });
        for (key, value) in members.as_object().expect("members are an object") {
            params[key] = value.clone();
        }
        json!({ "jsonrpc": "2.0", "id": 41, "method": "hew.doc.transact", "params": params })
            .to_string()
    }

    /// `line` with the envelope's `document` member.
    fn addressed(line: &str, document: &str) -> String {
        let mut frame: Value = serde_json::from_str(line).unwrap();
        frame["document"] = json!(document);
        frame.to_string()
    }

    /// Every command the shell answers: the cases below run over the two
    /// lists, so a command that joins either one is covered.
    fn all_shell_answered() -> Vec<&'static str> {
        let methods = shell_answered();
        assert!(methods.contains(&"hew.doc.save"));
        assert!(methods.contains(&"hew.plugin.activity"));
        assert!(methods.contains(&"hew.plugin.console"));
        methods
    }

    const MOVED: &str =
        "The document changed since this envelope was computed. Read it again and resend.";

    /// The dispatcher's `generation_moved` reply (`crates/api`,
    /// `tests/transact_envelope.rs`).
    fn moved_reply(id: Value, expected: u64, actual: u64) -> Value {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": -32000,
                "message": "refused",
                "data": {
                    "refusal": "generation_moved",
                    "failed_index": 0,
                    "failed_method": "hew.doc.transact",
                    "detail": { "expected": expected, "actual": actual },
                    "explanation": MOVED,
                }
            }
        })
    }

    fn rpc_error(id: Value, code: i64) -> String {
        json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": "m" } }).to_string()
    }

    /// How the fake window answers the probe.
    enum Probe {
        /// An error with this code, under the probe's id.
        Code(i64),
        /// `generation_moved`, under the probe's id.
        Moved,
        /// This reply as it stands.
        Verbatim(String),
        Fails(SendError),
    }

    /// A [`HostSide`] with no app behind it, recording what the router
    /// asks of it, in order.
    struct Fake {
        calls: Vec<String>,
        conn_window: HashMap<u32, String>,
        opened: HashMap<String, bool>,
        probe: Option<Probe>,
        session_fails: bool,
        /// The frames sent, with the window and the patience given each.
        sent: Vec<(String, Value, Duration)>,
        aborted: Vec<String>,
        gone: Vec<String>,
        /// No document window is open at all.
        no_window: bool,
        /// What `run_host_command` was handed.
        carried: Option<Option<CarriedGeneration>>,
        result: Option<Result<Value, Refused>>,
    }

    impl Fake {
        /// Connection 1, current window `main`, whose probe passes.
        fn new() -> Fake {
            Fake {
                calls: Vec::new(),
                conn_window: HashMap::from([(1, "main".to_string())]),
                opened: HashMap::from([("main".to_string(), true)]),
                probe: Some(Probe::Code(-32602)),
                session_fails: false,
                sent: Vec::new(),
                aborted: Vec::new(),
                gone: Vec::new(),
                no_window: false,
                carried: None,
                result: Some(Ok(json!({ "ran": true }))),
            }
        }

        fn with_probe(probe: Probe) -> Fake {
            let mut fake = Fake::new();
            fake.probe = Some(probe);
            fake
        }

        fn unattached() -> Fake {
            let mut fake = Fake::new();
            fake.conn_window.clear();
            fake
        }

        fn ran(&self) -> bool {
            self.carried.is_some()
        }
    }

    impl HostSide for Fake {
        /// `doc_N` names window `main-N`; `doc_1` names `main`.
        fn resolve_document(&mut self, query: &str) -> Result<String, Refused> {
            self.calls.push(format!("resolve {query}"));
            match query.strip_prefix("doc_") {
                Some("1") => Ok("main".into()),
                Some("9") => Err(Refused::new("unknown_document", "no such document")),
                Some(n) => Ok(format!("main-{n}")),
                None => Err(Refused::new("unknown_document", "no such document")),
            }
        }

        fn ensure_session(&mut self, label: &str) -> Result<(), Refused> {
            self.calls.push(format!("session {label}"));
            if self.session_fails {
                return Err(Refused::new("window_not_ready", "still starting"));
            }
            self.opened.insert(label.to_string(), true);
            Ok(())
        }

        fn current_window(&mut self) -> Option<String> {
            self.conn_window.get(&1).cloned()
        }

        fn next_probe_id(&mut self) -> String {
            "hew-probe-77".into()
        }

        fn send_and_await(
            &mut self,
            label: &str,
            line: &str,
            timeout: Duration,
        ) -> Result<String, SendError> {
            self.calls.push(format!("send {label}"));
            let frame: Value = serde_json::from_str(line).unwrap();
            let id = frame["id"].clone();
            let expected = frame["params"]["expect_generation"].as_u64().unwrap_or(0);
            self.sent.push((label.to_string(), frame, timeout));
            match self.probe.take().expect("one probe at most") {
                Probe::Code(code) => Ok(rpc_error(id, code)),
                Probe::Moved => Ok(moved_reply(id, expected, expected + 1).to_string()),
                Probe::Verbatim(reply) => Ok(reply),
                Probe::Fails(e) => Err(e),
            }
        }

        fn abort(&mut self, label: &str) {
            self.aborted.push(label.to_string());
        }

        fn detach_gone(&mut self, label: &str) -> bool {
            self.gone.push(label.to_string());
            detach_gone(&mut self.conn_window, &mut self.opened, 1, label)
        }

        fn document_window_open(&mut self) -> bool {
            !self.no_window
        }

        fn run_host_command(
            &mut self,
            method: &'static str,
            _params: &Value,
            carried: Option<CarriedGeneration>,
        ) -> Result<Value, Refused> {
            self.calls.push(format!("run {method}"));
            self.carried = Some(carried);
            self.result.take().expect("run once")
        }
    }

    /// Runs `line`'s host command against `fake`, hello done.
    fn run_arm(fake: &mut Fake, line: &str) -> Outcome {
        let routed = classify(line);
        assert!(matches!(routed, Routed::Host { .. }), "{line}: {routed:?}");
        host_arm(fake, true, line, routed)
    }

    /// A reply that leaves the connection open.
    fn kept(outcome: Outcome) -> Value {
        match outcome {
            Outcome::Reply(reply) => serde_json::from_str(&reply).unwrap(),
            Outcome::ReplyThenClose(reply) => panic!("closes: {reply}"),
            Outcome::NoReply => panic!("no reply"),
            Outcome::Close => panic!("closed without a reply"),
        }
    }

    // --- no document window

    #[test]
    fn plugin_dev_and_reload_answer_no_document_with_no_document_window() {
        for method in ["hew.plugin.dev", "hew.plugin.reload"] {
            let mut fake = Fake::unattached();
            fake.no_window = true;
            let line = format!(r#"{{"jsonrpc":"2.0","id":5,"method":"{method}","params":{{}}}}"#);
            let reply = kept(run_arm(&mut fake, &line));
            assert_eq!(reply["error"]["code"], -32002, "{method}: {reply}");
            assert_eq!(reply["error"]["message"], "no document attached");
            assert!(!fake.ran(), "{method}: nothing ran");
        }
    }

    #[test]
    fn plugin_dev_and_reload_run_with_a_window_open_and_no_attachment() {
        for method in ["hew.plugin.dev", "hew.plugin.reload"] {
            let mut fake = Fake::unattached();
            let line = format!(r#"{{"jsonrpc":"2.0","id":5,"method":"{method}","params":{{}}}}"#);
            kept(run_arm(&mut fake, &line));
            assert!(fake.ran(), "{method}");
        }
    }

    #[test]
    fn the_reading_plugin_commands_answer_with_no_document_window() {
        for method in [
            "hew.plugin.list",
            "hew.plugin.activity",
            "hew.plugin.console",
        ] {
            let mut fake = Fake::unattached();
            fake.no_window = true;
            let line = format!(r#"{{"jsonrpc":"2.0","id":5,"method":"{method}","params":{{}}}}"#);
            kept(run_arm(&mut fake, &line));
            assert!(fake.ran(), "{method}");
        }
    }

    // --- expect_generation

    #[test]
    fn a_wrapped_commands_expect_generation_is_read_from_the_envelope() {
        for method in all_shell_answered() {
            let line = enveloped(method, json!({ "expect_generation": 7 }));
            match classify(&line) {
                Routed::Host {
                    method: m,
                    wrapped: true,
                    expect_generation: Some(7),
                    ..
                } => assert_eq!(m, method),
                other => panic!("{method}: {other:?}"),
            }
            match classify(&enveloped(method, json!({}))) {
                Routed::Host {
                    expect_generation: None,
                    ..
                } => {}
                other => panic!("{method}: {other:?}"),
            }
            // A bare command has no envelope: its params are the command's.
            let bare = format!(
                r#"{{"jsonrpc":"2.0","id":1,"method":"{method}","params":{{"expect_generation":7,"label":"x"}}}}"#
            );
            match classify(&bare) {
                Routed::Host {
                    wrapped: false,
                    label: None,
                    expect_generation: None,
                    ..
                } => {}
                other => panic!("{method}: {other:?}"),
            }
        }
    }

    #[test]
    fn the_probe_is_an_empty_transaction_with_the_clients_generation() {
        let frame: Value = serde_json::from_str(&probe_frame("hew-probe-3", 7)).unwrap();
        assert_eq!(
            frame,
            json!({
                "jsonrpc": "2.0",
                "id": "hew-probe-3",
                "method": "hew.doc.transact",
                "params": { "expect_generation": 7, "commands": [] }
            })
        );
        let large: Value = serde_json::from_str(&probe_frame("hew-probe-4", u64::MAX)).unwrap();
        assert_eq!(
            large["params"]["expect_generation"].as_u64(),
            Some(u64::MAX)
        );
    }

    /// The reply `verdict` passes on.
    fn answered(verdict: ProbeVerdict) -> Value {
        match verdict {
            ProbeVerdict::Answer(reply) => serde_json::from_str(&reply).unwrap(),
            ProbeVerdict::Proceed => panic!("went on to the command"),
        }
    }

    #[test]
    fn the_probe_goes_on_only_when_the_generation_check_passed() {
        let probe = "hew-probe-3";
        for client in [json!(41), json!("client-id")] {
            for code in [-32602, -32002] {
                assert_eq!(
                    probe_verdict(&rpc_error(json!(probe), code), probe, &client),
                    ProbeVerdict::Proceed,
                    "{code}"
                );
            }
        }
    }

    /// Whatever else the probe gets back is the client's reply, with the
    /// client's id in place of the probe's and nothing else changed.
    #[test]
    fn a_passed_on_probe_reply_carries_the_clients_id() {
        let probe = "hew-probe-3";
        for client in [json!(41), json!("client-id")] {
            for reply in [
                moved_reply(json!(probe), 7, 9),
                serde_json::from_str(&rpc_error(json!(probe), -32004)).unwrap(),
                serde_json::from_str(&rpc_error(json!(probe), -32001)).unwrap(),
                serde_json::from_str(&rpc_error(json!(probe), -32003)).unwrap(),
                json!({ "jsonrpc": "2.0", "id": probe, "error": { "code": -32000, "message": "refused", "data": { "refusal": "document_busy" } } }),
                // An empty transaction never succeeds.
                json!({ "jsonrpc": "2.0", "id": probe, "result": {} }),
                // Not the probe's reply, so its code says nothing.
                serde_json::from_str(&rpc_error(json!("hew-probe-2"), -32602)).unwrap(),
                serde_json::from_str(&rpc_error(json!("hew-probe-2"), -32002)).unwrap(),
            ] {
                let mut expected = reply.clone();
                expected["id"] = client.clone();
                assert_eq!(
                    answered(probe_verdict(&reply.to_string(), probe, &client)),
                    expected,
                    "{reply}"
                );
            }
        }
    }

    #[test]
    fn a_stale_generation_refuses_before_any_command_runs() {
        for method in all_shell_answered() {
            let line = enveloped(method, json!({ "expect_generation": 7, "label": "Mine" }));
            let mut fake = Fake::with_probe(Probe::Moved);
            assert_eq!(
                kept(run_arm(&mut fake, &line)),
                moved_reply(json!(41), 7, 8),
                "{method}"
            );
            assert!(!fake.ran(), "{method}");
            assert_eq!(fake.calls, ["send main"], "{method}");
        }
    }

    #[test]
    fn a_current_generation_probes_then_runs_the_command() {
        for method in all_shell_answered() {
            for code in [-32602, -32002] {
                let line = enveloped(method, json!({ "expect_generation": 7 }));
                let mut fake = Fake::with_probe(Probe::Code(code));
                let reply = kept(run_arm(&mut fake, &line));
                assert_eq!(reply["result"]["results"][0]["ran"], true, "{method}");
                assert_eq!(
                    fake.calls,
                    ["send main".to_string(), format!("run {method}")],
                    "{method}"
                );
                let (_, frame, patience) = &fake.sent[0];
                assert_eq!(
                    *frame,
                    serde_json::from_str::<Value>(&probe_frame("hew-probe-77", 7)).unwrap()
                );
                // A forward's patience, not a readiness probe's: a busy
                // window must not cost the client its connection.
                assert_eq!(*patience, REPLY_TIMEOUT);
                assert!(fake.aborted.is_empty() && fake.gone.is_empty());
            }
        }
    }

    #[test]
    fn without_expect_generation_nothing_is_probed() {
        for method in all_shell_answered() {
            let bare = format!(r#"{{"jsonrpc":"2.0","id":41,"method":"{method}","params":{{}}}}"#);
            for line in [bare, enveloped(method, json!({}))] {
                // With no window either: the command decides what it needs.
                let mut fake = Fake::unattached();
                kept(run_arm(&mut fake, &line));
                assert_eq!(fake.calls, [format!("run {method}")], "{method}");
                assert_eq!(fake.carried, Some(None), "{method}");
            }
        }
    }

    #[test]
    fn hello_is_checked_before_the_probe() {
        for method in all_shell_answered() {
            let line = enveloped(method, json!({ "expect_generation": 7 }));
            for mut fake in [Fake::new(), Fake::unattached()] {
                let reply = kept(host_arm(&mut fake, false, &line, classify(&line)));
                assert_eq!(reply["error"]["code"], -32004, "{method}");
                assert_eq!(reply["id"], 41, "{method}");
                assert!(fake.calls.is_empty(), "{method}: {:?}", fake.calls);
            }
        }
    }

    #[test]
    fn the_probe_goes_to_the_envelopes_document_in_a_ready_session() {
        for method in all_shell_answered() {
            let line = addressed(
                &enveloped(method, json!({ "expect_generation": 7 })),
                "doc_2",
            );
            let mut fake = Fake::new();
            kept(run_arm(&mut fake, &line));
            assert_eq!(
                fake.calls,
                [
                    "resolve doc_2".to_string(),
                    "session main-2".to_string(),
                    "send main-2".to_string(),
                    format!("run {method}"),
                ],
                "{method}"
            );
        }
    }

    /// `expect_generation` is the envelope document's generation
    /// (HEW_API.md §6.5), also when the command's own `document` names
    /// another one.
    #[test]
    fn the_generation_probed_is_the_envelopes_not_a_params_document() {
        let line = enveloped_command(
            json!({ "method": "hew.doc.close", "params": { "document": "doc_2" } }),
            json!({ "expect_generation": 7 }),
        );
        let mut fake = Fake::new();
        kept(run_arm(&mut fake, &line));
        assert_eq!(fake.calls, ["send main", "run hew.doc.close"]);
        assert_eq!(
            fake.carried,
            Some(Some(CarriedGeneration {
                window: "main".into(),
                expect_generation: 7
            }))
        );
    }

    /// A target that cannot be had answers as a forward's does, naming the
    /// envelope's method, and nothing runs.
    #[test]
    fn a_probe_target_that_cannot_be_had_refuses_naming_the_envelope() {
        for method in all_shell_answered() {
            let line = enveloped(method, json!({ "expect_generation": 7 }));
            for (document, session_fails, name) in [
                ("doc_9", false, "unknown_document"),
                ("doc_2", true, "window_not_ready"),
            ] {
                let line = addressed(&line, document);
                // `attach` and the other commands that take a target get
                // the envelope's `document` as a param too; the refusal is
                // still the envelope's.
                let mut fake = Fake::new();
                fake.session_fails = session_fails;
                let reply = kept(run_arm(&mut fake, &line));
                assert_eq!(reply["id"], 41);
                assert_eq!(reply["error"]["data"]["refusal"], name, "{method}");
                assert_eq!(
                    reply["error"]["data"]["failed_method"], "hew.doc.transact",
                    "{method}"
                );
                assert!(!fake.ran() && fake.sent.is_empty(), "{method}");
            }
        }
    }

    fn assert_no_document(reply: Value) {
        assert_eq!(reply["id"], 41, "{reply}");
        assert_eq!(reply["error"]["code"], -32002, "{reply}");
        assert_eq!(reply["error"]["message"], "no document attached", "{reply}");
    }

    /// With no current window and no envelope `document`, there is no
    /// generation to check: even a command that needs no attached document
    /// answers `-32002`, whether the envelope is to be probed or forwarded
    /// for its refusal.
    fn assert_needs_a_window(method: &'static str) {
        let line = enveloped(method, json!({ "expect_generation": 7 }));
        let mut fake = Fake::unattached();
        assert_no_document(kept(run_arm(&mut fake, &line)));
        assert!(!fake.ran() && fake.sent.is_empty());

        for members in [json!({ "label": 5 }), json!({ "coalesce": "" })] {
            let line = enveloped(method, members);
            let Routed::Forward {
                method: frame_method,
                document: None,
                ..
            } = classify(&line)
            else {
                panic!("{line} should forward");
            };
            let mut fake = Fake::unattached();
            let reply = envelope_target(&mut fake, &json!(41), &frame_method, None)
                .expect_err("no window to forward to");
            assert_no_document(serde_json::from_str(&reply).unwrap());
        }
    }

    #[test]
    fn a_checked_new_with_no_window_to_ask_answers_no_document() {
        assert_needs_a_window("hew.doc.new");
    }

    #[test]
    fn a_checked_open_with_no_window_to_ask_answers_no_document() {
        assert_needs_a_window("hew.doc.open");
    }

    // --- the probe's failures

    #[test]
    fn a_passed_on_probe_reply_ends_the_command() {
        let line = enveloped("hew.doc.revert", json!({ "expect_generation": 7 }));
        for probe in [
            Probe::Code(-32004),
            Probe::Verbatim(rpc_error(json!("hew-probe-1"), -32602)),
        ] {
            let mut fake = Fake::with_probe(probe);
            let reply = kept(run_arm(&mut fake, &line));
            assert_eq!(reply["id"], 41, "{reply}");
            assert!(reply.get("error").is_some(), "{reply}");
            assert!(!fake.ran());
        }
    }

    /// A late probe reply must never answer a later request, so a timeout
    /// ends the connection, as a forward's does.
    #[test]
    fn a_probe_timeout_answers_aborts_and_closes() {
        for method in all_shell_answered() {
            for (document, window) in [(None, "main"), (Some("doc_2"), "main-2")] {
                let mut line = enveloped(method, json!({ "expect_generation": 7 }));
                if let Some(document) = document {
                    line = addressed(&line, document);
                }
                let mut fake = Fake::with_probe(Probe::Fails(SendError::Timeout));
                match run_arm(&mut fake, &line) {
                    Outcome::ReplyThenClose(reply) => {
                        // Synthesized from the client's line: its id.
                        assert_eq!(reply, crate::live::synthesize_timeout_reply(&line));
                        let reply: Value = serde_json::from_str(&reply).unwrap();
                        assert_eq!(reply["id"], 41, "{reply}");
                    }
                    _ => panic!("{method}: a timeout closes the connection"),
                }
                assert_eq!(fake.aborted, [window], "{method}");
                assert!(!fake.ran(), "{method}");
            }
        }
    }

    #[test]
    fn a_probe_whose_current_window_went_detaches_and_answers_no_document() {
        for (document, window) in [(None, "main"), (Some("doc_1"), "main")] {
            let mut line = enveloped("hew.doc.revert", json!({ "expect_generation": 7 }));
            if let Some(document) = document {
                line = addressed(&line, document);
            }
            let mut fake = Fake::with_probe(Probe::Fails(SendError::WindowGone));
            let reply = kept(run_arm(&mut fake, &line));
            assert_eq!(reply["id"], 41);
            assert_eq!(reply["error"]["code"], -32002);
            assert_eq!(
                reply["error"]["message"],
                "the attached document's window closed"
            );
            assert_eq!(fake.gone, [window]);
            assert!(fake.conn_window.is_empty());
            assert!(!fake.ran());
        }
    }

    #[test]
    fn a_probe_whose_other_window_went_keeps_the_attachment() {
        let line = addressed(
            &enveloped("hew.doc.revert", json!({ "expect_generation": 7 })),
            "doc_2",
        );
        let mut fake = Fake::with_probe(Probe::Fails(SendError::WindowGone));
        let reply = kept(run_arm(&mut fake, &line));
        assert_eq!(reply["id"], 41);
        assert_eq!(reply["error"]["data"]["refusal"], "unknown_document");
        assert_eq!(reply["error"]["data"]["failed_method"], "hew.doc.transact");
        assert_eq!(fake.gone, ["main-2"]);
        assert_eq!(fake.conn_window.get(&1).map(String::as_str), Some("main"));
        assert!(!fake.opened.contains_key("main-2"));
        assert!(fake.opened.contains_key("main"));
        assert!(!fake.ran());
    }

    // --- WindowGone

    #[test]
    fn only_the_window_that_went_is_detached() {
        let windows = || {
            (
                HashMap::from([(1, "main".to_string()), (2, "main-2".to_string())]),
                HashMap::from([("main".to_string(), true), ("main-2".to_string(), true)]),
            )
        };
        let (mut conn_window, mut opened) = windows();
        assert!(!detach_gone(&mut conn_window, &mut opened, 1, "main-2"));
        // Neither this connection's attachment nor another's.
        assert_eq!(conn_window, windows().0);
        assert_eq!(opened, HashMap::from([("main".to_string(), true)]));

        let (mut conn_window, mut opened) = windows();
        assert!(detach_gone(&mut conn_window, &mut opened, 1, "main"));
        assert_eq!(conn_window, HashMap::from([(2, "main-2".to_string())]));
        assert_eq!(opened, HashMap::from([("main-2".to_string(), true)]));
    }

    #[test]
    fn a_gone_windows_reply_depends_on_whether_it_was_the_current_one() {
        for method in ["hew.query.objects", "hew.doc.transact"] {
            let current: Value =
                serde_json::from_str(&window_gone_reply(&json!(41), method, true)).unwrap();
            assert_eq!(current["id"], 41);
            assert_eq!(current["error"]["code"], -32002);
            assert_eq!(
                current["error"]["message"],
                "the attached document's window closed"
            );
            let named: Value =
                serde_json::from_str(&window_gone_reply(&json!(41), method, false)).unwrap();
            assert_eq!(named["id"], 41);
            assert_eq!(named["error"]["code"], -32000);
            assert_eq!(named["error"]["data"]["refusal"], "unknown_document");
            assert_eq!(named["error"]["data"]["failed_method"], method);
            assert_eq!(named["error"]["data"]["failed_index"], 0);
            assert_eq!(
                named["error"]["data"]["explanation"],
                "That document's window has closed."
            );
        }
    }

    // --- label and coalesce

    /// The envelope members, as JSON text, and whether the dispatcher
    /// accepts them. `crates/api/tests/transact_envelope.rs` holds the
    /// same list and checks it against `TxParams`: change both together.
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

    /// The shell answers exactly the envelopes the dispatcher accepts; the
    /// rest are forwarded byte for byte for the dispatcher's own refusal.
    #[test]
    fn the_shell_reads_an_envelope_as_the_dispatcher_does() {
        for method in all_shell_answered() {
            for (fixture, accepted) in TX_ENVELOPE_FIXTURES {
                // Spliced as text, so each value keeps its JSON spelling.
                let params = fixture.replace("hew.doc.focus", method);
                let line = format!(
                    r#"{{"jsonrpc":"2.0","id":41,"method":"hew.doc.transact","params":{params}}}"#
                );
                match classify(&line) {
                    Routed::Host {
                        method: m,
                        wrapped: true,
                        ..
                    } => {
                        assert!(accepted, "{method}: answered what is refused: {fixture}");
                        assert_eq!(m, method);
                    }
                    Routed::Forward {
                        line: forwarded,
                        document,
                        needs_reply,
                        method: frame_method,
                        ..
                    } => {
                        assert!(!accepted, "{method}: forwarded what is accepted: {fixture}");
                        assert_eq!(forwarded, line, "{method}: {fixture}");
                        assert_eq!(document, None);
                        assert!(needs_reply);
                        assert_eq!(frame_method, "hew.doc.transact");
                    }
                    other => panic!("{method} {fixture}: {other:?}"),
                }
            }
        }
    }

    #[test]
    fn a_bad_label_or_coalesce_is_the_dispatchers_to_refuse() {
        for method in all_shell_answered() {
            for command_and_members in [
                (json!({ "method": method }), json!({ "label": 5 })),
                (json!({ "method": method }), json!({ "coalesce": "" })),
                (
                    json!({ "method": method }),
                    json!({ "coalesce": "a".repeat(65) }),
                ),
                (json!({ "method": method, "as": 3 }), json!({})),
                // With a stale generation too, the dispatcher's order of
                // refusals applies.
                (
                    json!({ "method": method }),
                    json!({ "label": 5, "expect_generation": 7 }),
                ),
                (
                    json!({ "method": method }),
                    json!({ "coalesce": "", "expect_generation": 7 }),
                ),
            ] {
                let (command, members) = command_and_members;
                let line = enveloped_command(command, members);
                assert!(
                    matches!(
                        classify(&line),
                        Routed::Forward { line: ref forwarded, document: None, needs_reply: true, .. }
                            if *forwarded == line
                    ),
                    "{line}"
                );
                // The envelope's `document` is the forward's target.
                match classify(&addressed(&line, "doc_2")) {
                    Routed::Forward {
                        line: forwarded,
                        document,
                        ..
                    } => {
                        assert_eq!(document.as_deref(), Some("doc_2"));
                        assert_eq!(
                            serde_json::from_str::<Value>(&forwarded).unwrap(),
                            serde_json::from_str::<Value>(&line).unwrap()
                        );
                    }
                    other => panic!("{line}: {other:?}"),
                }
            }
            let longest = enveloped(method, json!({ "coalesce": "a".repeat(64) }));
            assert!(
                matches!(classify(&longest), Routed::Host { .. }),
                "{method}"
            );
        }
    }

    // --- the label echoed

    #[test]
    fn the_reply_echoes_the_clients_label() {
        for method in all_shell_answered() {
            // The command's own `params.label` is not the envelope's.
            let command = json!({ "method": method, "params": { "label": "inner" } });
            for (members, label, echoed) in [
                (json!({ "label": "Save it" }), Some("Save it"), "Save it"),
                (json!({ "label": "" }), Some(""), ""),
                (json!({ "label": null }), None, method),
                (json!({}), None, method),
            ] {
                let line = enveloped_command(command.clone(), members);
                match classify(&line) {
                    Routed::Host { label: read, .. } => {
                        assert_eq!(read.as_deref(), label, "{method}")
                    }
                    other => panic!("{method}: {other:?}"),
                }
                let mut fake = Fake::new();
                assert_eq!(
                    kept(run_arm(&mut fake, &line))["result"],
                    json!({ "results": [{ "ran": true }], "label": echoed }),
                    "{method}"
                );
            }
        }
    }

    #[test]
    fn command_reply_answers_the_label_it_is_given() {
        let wrapped: Value = serde_json::from_str(&command_reply(
            &json!(1),
            "hew.doc.save",
            true,
            Some("Save it"),
            json!({}),
        ))
        .unwrap();
        assert_eq!(wrapped["result"]["label"], "Save it");
        // A bare command's result has no envelope to label.
        let bare: Value = serde_json::from_str(&command_reply(
            &json!(1),
            "hew.doc.save",
            false,
            None,
            json!({}),
        ))
        .unwrap();
        assert_eq!(bare["result"], json!({}));
    }

    // --- forward errors name the failed method

    #[test]
    fn a_forward_carries_its_frames_method() {
        for (line, method) in [
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"hew.query.objects","document":"doc_9"}"#,
                "hew.query.objects",
            ),
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"hew.doc.transact","params":{"commands":[{"method":"hew.query.scene"},{"method":"hew.query.objects"}]},"document":"doc_9"}"#,
                "hew.doc.transact",
            ),
            (r#"{"jsonrpc":"2.0","id":1}"#, ""),
            ("{nope", ""),
        ] {
            match classify(line) {
                Routed::Forward { method: read, .. } => assert_eq!(read, method, "{line}"),
                other => panic!("{line}: {other:?}"),
            }
        }
        // A save or revert the app cannot do is forwarded as the envelope.
        for method in ["hew.doc.save", "hew.doc.revert"] {
            match classify_skipping(&enveloped(method, json!({})), Some(method)) {
                Routed::Forward { method: read, .. } => assert_eq!(read, "hew.doc.transact"),
                other => panic!("{method}: {other:?}"),
            }
        }
    }

    #[test]
    fn a_forward_refusal_names_the_method_that_failed() {
        for method in ["hew.query.objects", "hew.doc.transact"] {
            for (document, session_fails, name) in [
                ("doc_9", false, "unknown_document"),
                ("doc_2", true, "window_not_ready"),
            ] {
                let mut fake = Fake::new();
                fake.session_fails = session_fails;
                let reply = envelope_target(&mut fake, &json!(41), method, Some(document))
                    .expect_err("refused");
                let reply: Value = serde_json::from_str(&reply).unwrap();
                assert_eq!(reply["id"], 41);
                assert_eq!(reply["error"]["data"]["refusal"], name);
                assert_eq!(reply["error"]["data"]["failed_method"], method);
                assert_eq!(reply["error"]["data"]["failed_index"], 0);
            }
        }
        // The two targets that can be had: a named one, with its session
        // made ready, and the current window as it stands.
        let mut fake = Fake::new();
        assert_eq!(
            envelope_target(&mut fake, &json!(1), "hew.query.scene", Some("doc_2")),
            Ok("main-2".to_string())
        );
        assert_eq!(fake.calls, ["resolve doc_2", "session main-2"]);
        let mut fake = Fake::new();
        assert_eq!(
            envelope_target(&mut fake, &json!(1), "hew.query.scene", None),
            Ok("main".to_string())
        );
        assert!(fake.calls.is_empty());
    }

    // --- invalid params

    /// The dispatcher names the command of an envelope whose params are
    /// wrong; a bare command's text is unchanged.
    #[test]
    fn a_wrapped_commands_invalid_params_names_command_0() {
        for method in all_shell_answered() {
            for name in ["invalid_params", "invalid_path", "invalid_focus"] {
                let bare = format!(r#"{{"jsonrpc":"2.0","id":41,"method":"{method}"}}"#);
                for (line, message) in [
                    (enveloped(method, json!({})), "command 0: why it is wrong"),
                    (bare, "why it is wrong"),
                ] {
                    let mut fake = Fake::new();
                    fake.result = Some(Err(Refused::new(name, "why it is wrong")));
                    let reply = kept(run_arm(&mut fake, &line));
                    assert_eq!(reply["error"]["code"], -32602, "{method} {name}");
                    assert_eq!(reply["error"]["message"], message, "{method} {name}");
                }
            }
            // A typed refusal's explanation is left as it is, and names
            // the command.
            let mut fake = Fake::new();
            fake.result = Some(Err(Refused::new("last_document", "why")));
            let reply = kept(run_arm(&mut fake, &enveloped(method, json!({}))));
            assert_eq!(reply["error"]["data"]["explanation"], "why");
            assert_eq!(reply["error"]["data"]["failed_method"], method);
        }
    }

    // --- the generation carried to the window's operation

    /// The three commands whose operation changes or writes the document
    /// carry the checked generation to the window, which compares it again
    /// just before acting.
    #[test]
    fn only_save_revert_and_close_carry_the_generation() {
        for method in all_shell_answered() {
            let line = addressed(
                &enveloped(method, json!({ "expect_generation": 7 })),
                "doc_2",
            );
            let mut fake = Fake::new();
            kept(run_arm(&mut fake, &line));
            let expected = matches!(method, "hew.doc.save" | "hew.doc.revert" | "hew.doc.close")
                .then(|| CarriedGeneration {
                    window: "main-2".into(),
                    expect_generation: 7,
                });
            assert_eq!(fake.carried, Some(expected), "{method}");
        }
    }

    #[test]
    fn only_the_first_operation_in_the_probed_window_gets_the_generation() {
        let carried = || {
            Some(CarriedGeneration {
                window: "main".into(),
                expect_generation: 7,
            })
        };
        let args = json!({ "discard": true });
        let mut held = carried();
        assert_eq!(
            op_args(args.clone(), "main", &mut held),
            json!({ "discard": true, "expect_generation": 7 })
        );
        // A command's second operation must not refuse its own first.
        assert_eq!(op_args(args.clone(), "main", &mut held), args);

        // Another window's document has another generation: the value is
        // not its own, and no later operation gets it either.
        let mut held = carried();
        assert_eq!(op_args(args.clone(), "main-2", &mut held), args);
        assert_eq!(op_args(args.clone(), "main", &mut held), args);

        assert_eq!(op_args(args.clone(), "main", &mut None), args);
    }

    #[test]
    fn an_operations_answer_keeps_its_detail() {
        let e = op_error(&json!({
            "opId": 3, "ok": false, "refusal": "generation_moved",
            "message": MOVED, "detail": { "expected": 7, "actual": 8 }
        }));
        assert_eq!(e.refusal, "generation_moved");
        assert_eq!(e.message, MOVED);
        assert_eq!(e.detail, json!({ "expected": 7, "actual": 8 }));
        // What an answer leaves out reads as it always has.
        let e = op_error(&json!({ "ok": false }));
        assert_eq!(e.refusal, "window_not_ready");
        assert_eq!(e.message, "The window could not do that.");
        assert_eq!(e.detail, json!({}));
    }

    #[test]
    fn only_generation_moved_is_passed_through_from_an_operation() {
        for refusal in ["unsaved_changes", "load_failed", "window_not_ready"] {
            assert!(
                generation_refusal(&op_error(&json!({ "ok": false, "refusal": refusal })))
                    .is_none(),
                "{refusal}"
            );
        }
    }

    /// A refusal from the window's operation reaches the client as the
    /// probe's does.
    #[test]
    fn an_operations_generation_moved_replies_as_the_probes_does() {
        for method in ["hew.doc.save", "hew.doc.revert", "hew.doc.close"] {
            let line = enveloped(method, json!({ "expect_generation": 7, "label": "Mine" }));
            let mut by_probe = Fake::with_probe(Probe::Moved);
            let from_probe = kept(run_arm(&mut by_probe, &line));

            let error = op_error(&json!({
                "ok": false, "refusal": "generation_moved",
                "message": MOVED, "detail": { "expected": 7, "actual": 8 }
            }));
            let mut by_op = Fake::new();
            by_op.result = Some(Err(
                generation_refusal(&error).expect("generation_moved passes through")
            ));
            assert_eq!(kept(run_arm(&mut by_op, &line)), from_probe, "{method}");
            assert_eq!(from_probe, moved_reply(json!(41), 7, 8), "{method}");
        }
    }
}
