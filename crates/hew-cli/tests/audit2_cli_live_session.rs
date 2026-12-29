//! `--live` transport, discovery and file results, against a fake app.
#![cfg(unix)]

mod audit2_cli_support;

use audit2_cli_support::*;
use serde_json::{Value, json};
use std::os::unix::net::UnixListener;
use std::process::Command;

/// Finding B-07: a live export to SketchUp says what the file could not
/// hold, as headless does.
#[test]
fn a_live_skp_export_reports_what_was_left_out() {
    let sb = Sandbox::new("notes");
    let mut doc = kernel::Document::new();
    doc.set_tag_hidden(vec!["A".to_string(), "Posts".to_string()], false);
    let _app = fake_app(&sb, doc, |_| None);
    let target = sb.root.join("a.skp");

    let out = sb.dispatch_live(
        "hew.doc.export",
        json!({ "format": "skp2021", "path": target.to_str().unwrap() }),
    );
    assert!(out.status.success(), "{}", describe(&out));
    assert!(target.exists(), "{}", describe(&out));
    let said = format!("{}{}", stdout(&out), String::from_utf8_lossy(&out.stderr));
    assert!(
        said.contains("nested tags"),
        "the caller is not told the file is lossy\n{}",
        describe(&out)
    );
}

/// Finding B-15: a live transaction that inserts a Library item by id beside
/// its edits succeeds, as the same transaction does headless.
#[test]
fn a_live_transaction_can_insert_a_library_item_beside_its_edits() {
    let sb = Sandbox::new("insert");
    let mut commands = draw_and_extrude();
    commands.push(json!({ "method": "hew.library.save", "params": {
        "name": "Leg", "selection": [{ "$ref": "box#/object_id" }] } }));
    // Make the item headless, straight into this sandbox's Library.
    let script = sb.root.join("make.json");
    std::fs::write(
        &script,
        serde_json::to_vec(&json!([
            { "jsonrpc": "2.0", "id": 1, "method": "hew.meta.hello", "params": { "protocol": 1 } },
            { "jsonrpc": "2.0", "id": 2, "method": "hew.doc.new", "params": {} },
            { "jsonrpc": "2.0", "id": 3, "method": "hew.doc.transact",
              "params": { "commands": commands } },
        ]))
        .unwrap(),
    )
    .unwrap();
    let made = sb.cli(&["run", script.to_str().unwrap()]);
    assert!(made.status.success(), "{}", describe(&made));
    let files = sb.library_files();
    let item = kernel::read_item_summary(&std::fs::read(&files[0]).unwrap()).unwrap();
    let id = item.doc_attrs["hew.library"]["id"].clone();
    assert!(id.is_string(), "{}", item.doc_attrs);
    let _app = fake_app(&sb, kernel::Document::new(), |_| None);
    let mut commands = draw_and_extrude();
    commands.push(json!({ "method": "hew.library.insert", "params": { "item": id } }));
    let out = sb.dispatch_live("hew.doc.transact", json!({ "commands": commands }));
    assert!(out.status.success(), "{}", describe(&out));
}

/// Finding B-16: a discovery file left by a crash, whose pid now belongs to
/// another program, does not stand in the way of the running app.
#[test]
fn a_stale_discovery_entry_does_not_block_the_running_app() {
    let sb = Sandbox::new("stale");
    let _app = fake_app(&sb, kernel::Document::new(), |_| None);
    let dead = sb.root.join("dead.sock");
    drop(UnixListener::bind(&dead).unwrap());
    let mut other = Command::new("sleep").arg("60").spawn().unwrap();
    sb.publish(other.id(), &dead);

    let out = sb.dispatch_live("hew.query.scene", json!({}));
    let _ = other.kill();
    let _ = other.wait();
    assert!(out.status.success(), "{}", describe(&out));
}

/// Finding B-17: a window named by its label stays reachable when the
/// working directory happens to hold a folder of that name.
#[test]
fn a_document_label_matching_a_local_folder_still_resolves() {
    let sb = Sandbox::new("label");
    std::fs::create_dir_all(sb.root.join("build")).unwrap();
    let app = fake_app(&sb, kernel::Document::new(), |frame| {
        let named = frame["method"] == "hew.doc.attach"
            && frame["params"]["document"].is_string()
            && frame["params"]["document"] != "build";
        named.then(|| {
            Action::Reply(json!({ "error": { "code": -32000, "message": "refused",
                "data": { "refusal": "unknown_document",
                          "explanation": "No open window has that name." } } }))
        })
    });

    let out = sb.cli(&[
        "dispatch",
        "hew.query.scene",
        "{}",
        "--live",
        "--document",
        "build",
    ]);
    let seen: Vec<Value> = app.seen.lock().unwrap().clone();
    assert!(out.status.success(), "{}\nsent: {seen:?}", describe(&out));
}

/// Finding B-14: after the app gives up on one request and closes the
/// connection, the MCP server still serves later calls.
#[test]
fn mcp_keeps_working_after_the_app_times_one_request_out() {
    let sb = Sandbox::new("closed");
    let mut timed_out = false;
    let _app = fake_app(&sb, kernel::Document::new(), move |frame| {
        if timed_out || frame["method"] != "hew.query.scene" {
            return None;
        }
        timed_out = true;
        Some(Action::ReplyThenClose(json!({ "error": { "code": -32003,
            "message": "timed out; the operation may still have been applied" } })))
    });
    let mut mcp = Mcp::start(&sb);
    let query = json!({ "method": "hew.query.scene" });
    let first = mcp.call("hew_query", query.clone());
    assert!(first.to_string().contains("timed out"), "{first}");
    let second = mcp.call("hew_query", query.clone());
    let third = mcp.call("hew_query", query);
    assert!(
        second["error"].is_null() || third["error"].is_null(),
        "every later call fails:\n{second}\n{third}"
    );
}

/// What [`lost_session`] observed.
struct Lost {
    /// Every frame the app received, the hello of each connection included.
    seen: Vec<Value>,
    /// The replies to the calls made after the timed-out one.
    replies: Vec<Value>,
}

/// An MCP session whose second `hew.query.scene` times out in the app, which
/// closes the connection, then makes `calls`. Every attach after the first
/// is refused when `refuse_attach` is set.
fn lost_session(tag: &str, refuse_attach: bool, calls: &[(&str, Value)]) -> Lost {
    let sb = Sandbox::new(tag);
    let mut attaches = 0;
    let mut timed_out = false;
    let app = fake_app(
        &sb,
        kernel::Document::new(),
        move |frame| match frame["method"].as_str().unwrap_or("") {
            "hew.doc.attach" => {
                attaches += 1;
                (refuse_attach && attaches > 1).then(|| {
                    Action::Reply(json!({ "error": { "code": -32000, "message": "refused",
                        "data": { "refusal": "window_not_ready", "explanation": "busy",
                            "failed_index": 0, "failed_method": "hew.doc.attach" } } }))
                })
            }
            "hew.query.scene" if !timed_out => {
                timed_out = true;
                Some(Action::ReplyThenClose(json!({ "error": { "code": -32003,
                    "message": "timed out; the operation may still have been applied" } })))
            }
            "hew.doc.close" | "hew.doc.save" | "hew.doc.revert" | "hew.doc.transact" => {
                Some(Action::Reply(json!({ "result": {} })))
            }
            _ => None,
        },
    );
    let mut mcp = Mcp::start(&sb);
    mcp.call("hew_query", json!({ "method": "hew.query.scene" }));
    std::thread::sleep(std::time::Duration::from_millis(200));
    let replies = calls
        .iter()
        .map(|(tool, args)| mcp.call(tool, args.clone()))
        .collect();
    let seen = app.seen.lock().unwrap().clone();
    Lost { seen, replies }
}

fn transact(method: &str, params: Value) -> (&'static str, Value) {
    (
        "hew_transact",
        json!({ "commands": [{ "method": method, "params": params }] }),
    )
}

/// The frames from the second connection's hello on.
fn after_reconnect(seen: &[Value]) -> &[Value] {
    let at = seen
        .iter()
        .rposition(|f| f["method"] == "hew.meta.hello")
        .unwrap();
    assert!(at > 0, "no second connection: {seen:#?}");
    &seen[at..]
}

/// Finding B-14: the new connection attaches the document the lost one was
/// attached to, and the timed-out request is not sent again.
#[test]
fn a_reconnect_attaches_the_same_document_and_resends_nothing() {
    let lost = lost_session("same", false, &[transact("hew.doc.close", json!({}))]);
    let after = after_reconnect(&lost.seen);
    let attach = after
        .iter()
        .find(|f| f["method"] == "hew.doc.attach")
        .expect("re-attach");
    assert_eq!(attach["params"]["document"], "doc_1", "{attach}");
    assert!(
        !after.iter().any(|f| f["method"] == "hew.query.scene"),
        "the failed request was resent: {after:#?}"
    );
}

/// Finding B-14: when the re-attach fails, the new connection is bound to
/// whatever window is in front, so close, save and revert name the
/// remembered document.
#[test]
fn close_save_and_revert_name_the_remembered_document_when_the_reattach_fails() {
    let calls = [
        transact("hew.doc.close", json!({ "discard": true })),
        transact(
            "hew.doc.close",
            json!({ "document": null, "discard": true }),
        ),
        transact("hew.doc.save", json!({})),
        transact("hew.doc.revert", json!({})),
        (
            "hew_transact",
            json!({ "commands": [{ "method": "hew.doc.close",
                "params": { "discard": true } }], "label": "x" }),
        ),
    ];
    let lost = lost_session("named", true, &calls);
    let sent: Vec<&Value> = after_reconnect(&lost.seen)
        .iter()
        .filter(|f| f["method"] == "hew.doc.transact")
        .collect();
    assert_eq!(sent.len(), calls.len(), "{:#?}", lost.replies);
    for frame in sent {
        assert_eq!(frame["document"], "doc_1", "{frame}");
        assert!(
            frame["params"]["commands"][0]["params"]
                .get("document")
                .is_none(),
            "a null member would override the name: {frame}"
        );
    }
}

/// Finding B-14: a document the caller names is left as named.
#[test]
fn a_named_document_is_not_replaced_by_the_remembered_one() {
    let lost = lost_session(
        "explicit",
        true,
        &[transact("hew.doc.close", json!({ "document": "doc_7" }))],
    );
    let close = after_reconnect(&lost.seen)
        .iter()
        .find(|f| f["method"] == "hew.doc.transact")
        .expect("sent");
    assert_eq!(
        close["params"]["commands"][0]["params"]["document"],
        "doc_7"
    );
}

/// Finding B-14: an app restarted since is another app, whose `doc_1` is
/// not the document this session was attached to.
#[test]
fn a_restarted_app_is_not_reconnected_to() {
    let sb = Sandbox::new("restart");
    let _app = fake_app(&sb, kernel::Document::new(), move |frame| {
        (frame["method"] == "hew.query.scene").then(|| {
            Action::ReplyThenClose(json!({ "error": { "code": -32003, "message": "timed out" } }))
        })
    });
    let mut mcp = Mcp::start(&sb);
    mcp.call("hew_query", json!({ "method": "hew.query.scene" }));
    // The same socket, published with another launch's token.
    let entry = std::fs::read_dir(sb.runtime.join("hew"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let mut instance: Value = serde_json::from_slice(&std::fs::read(&entry).unwrap()).unwrap();
    instance["token"] = json!("another-launch");
    std::fs::write(&entry, instance.to_string()).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(200));

    let close = mcp.call("hew_transact", transact("hew.doc.close", json!({})).1);
    assert!(
        close.to_string().contains("live transport error"),
        "{close}"
    );
    let seen = _app.seen.lock().unwrap().clone();
    assert!(
        !seen.iter().any(|f| f["method"] == "hew.doc.transact"),
        "{seen:#?}"
    );
}

/// Finding B-14: after an open whose outcome is unknown, which document the
/// session meant to be attached to is unknown too; nothing is re-attached.
#[test]
fn a_timed_out_open_is_not_followed_by_a_reattach() {
    let sb = Sandbox::new("open");
    let app = fake_app(&sb, kernel::Document::new(), move |frame| {
        (frame["method"] == "hew.doc.transact").then(|| {
            Action::ReplyThenClose(json!({ "error": { "code": -32003, "message": "timed out" } }))
        })
    });
    let mut mcp = Mcp::start(&sb);
    mcp.call(
        "hew_transact",
        transact("hew.doc.open", json!({ "path": "/m/b.hew" })).1,
    );
    std::thread::sleep(std::time::Duration::from_millis(200));
    mcp.call(
        "hew_transact",
        transact("hew.doc.close", json!({ "discard": true })).1,
    );
    let seen = app.seen.lock().unwrap().clone();
    let closes = seen
        .iter()
        .filter(|f| f["params"]["commands"][0]["method"] == "hew.doc.close")
        .count();
    assert_eq!(closes, 0, "{seen:#?}");
}

/// Finding B-05: a reply that arrives after the client stopped waiting is
/// never handed to the next call as its own result. Waits out the client's
/// 120 s reply deadline.
#[test]
// Slow: waits out the 120 s client reply deadline. Run it with --ignored.
#[ignore = "slow: waits out the 120 s client reply deadline"]
fn mcp_never_answers_a_call_with_an_earlier_calls_late_reply() {
    let sb = Sandbox::new("late");
    let mut queries = 0;
    let _app = fake_app(&sb, kernel::Document::new(), move |frame| {
        if frame["method"] != "hew.query.scene" {
            return None;
        }
        queries += 1;
        Some(match queries {
            1 => Action::Hold(json!({ "result": { "marker": "answer-to-first" } })),
            _ => Action::Reply(json!({ "result": { "marker": "answer-to-second" } })),
        })
    });
    let mut mcp = Mcp::start(&sb);
    let query = json!({ "method": "hew.query.scene" });
    let first = mcp.call("hew_query", query.clone());
    assert!(first.to_string().contains("timed out"), "{first}");
    let second = mcp.call("hew_query", query);
    assert!(
        !second.to_string().contains("answer-to-first"),
        "the second call was given the first call's result: {second}"
    );
}

/// An MCP session whose first open of `/m/slow.hew` times out in the app,
/// which closes the connection. The app then serves its own document as
/// usual, and answers host commands itself.
fn after_a_timed_out_open(tag: &str) -> (Sandbox, FakeApp, Mcp) {
    let sb = Sandbox::new(tag);
    let app = fake_app(&sb, kernel::Document::new(), move |frame| {
        let command = &frame["params"]["commands"][0];
        match command["method"].as_str().unwrap_or("") {
            "hew.doc.open" if command["params"]["path"] == "/m/slow.hew" => {
                Some(Action::ReplyThenClose(
                    json!({ "error": { "code": -32003, "message": "timed out" } }),
                ))
            }
            "hew.doc.attach" | "hew.doc.open" => Some(Action::Reply(json!({ "result": {
                "results": [{ "document": { "id": "doc_2" } }], "label": null } }))),
            "hew.doc.close" | "hew.doc.save" | "hew.doc.revert" => {
                Some(Action::Reply(json!({ "result": {} })))
            }
            _ => None,
        }
    });
    let mut mcp = Mcp::start(&sb);
    let (tool, args) = transact("hew.doc.open", json!({ "path": "/m/slow.hew" }));
    mcp.call(tool, args);
    std::thread::sleep(std::time::Duration::from_millis(200));
    (sb, app, mcp)
}

fn worked(reply: &Value) -> bool {
    reply["error"].is_null() && reply["result"]["isError"] != true
}

/// After an open whose outcome is unknown, naming a document or opening one
/// puts the session to work again, on the same app, without a restart.
#[test]
fn an_explicit_attach_or_open_recovers_a_session_after_a_timed_out_open() {
    for (tag, method, params) in [
        ("reattach", "hew.doc.attach", json!({ "document": "doc_2" })),
        ("reopen", "hew.doc.open", json!({ "path": "/m/b.hew" })),
    ] {
        let (_sb, app, mut mcp) = after_a_timed_out_open(tag);
        let (tool, args) = transact(method, params);
        let reply = mcp.call(tool, args);
        assert!(worked(&reply), "{method}: {reply}");
        let (tool, args) = transact("hew.doc.save", json!({}));
        let reply = mcp.call(tool, args);
        assert!(worked(&reply), "{method}: {reply}");

        let seen = app.seen.lock().unwrap().clone();
        let after = after_reconnect(&seen);
        let sent = |wanted: &str| {
            after
                .iter()
                .filter(|f| f["params"]["commands"][0]["method"] == wanted)
                .count()
        };
        assert_eq!(sent(method), 1, "{after:#?}");
        assert_eq!(sent("hew.doc.save"), 1, "{after:#?}");
        assert!(
            !after.iter().any(|f| f["method"] == "hew.doc.attach"),
            "a document was attached that nobody named: {after:#?}"
        );
    }
}

/// Until then the new connection stands on whatever window is in front, so a
/// close, save, revert or attach that names no document is answered here.
#[test]
fn an_unnamed_close_save_or_revert_is_not_sent_after_a_timed_out_open() {
    let (_sb, app, mut mcp) = after_a_timed_out_open("unnamed");
    for params in [json!({}), json!({ "document": null })] {
        for method in ON_THE_FRONT_WINDOW {
            let (tool, args) = transact(method, params.clone());
            let reply = mcp.call(tool, args).to_string();
            assert!(reply.contains("unknown_document"), "{method}: {reply}");
        }
    }
    let (tool, args) = transact("hew.doc.close", json!({ "document": "doc_7" }));
    mcp.call(tool, args);

    let seen = app.seen.lock().unwrap().clone();
    let sent: Vec<&Value> = after_reconnect(&seen)
        .iter()
        .map(|f| &f["params"]["commands"][0])
        .filter(|c| !c.is_null())
        .collect();
    assert_eq!(sent.len(), 1, "{sent:#?}");
    assert_eq!(sent[0]["params"]["document"], "doc_7");
}

const ON_THE_FRONT_WINDOW: [&str; 4] = [
    "hew.doc.close",
    "hew.doc.save",
    "hew.doc.revert",
    "hew.doc.attach",
];

/// An open that got no answer leaves the connection open when the app answers
/// that it timed out. Which document the session is on is as unknown as after
/// a lost connection, so the unnamed `close`, `save`, `revert`, and `attach`
/// are refused without being sent, until a document is named.
#[test]
fn an_unanswered_open_on_an_open_connection_refuses_the_unnamed_commands() {
    let sb = Sandbox::new("noanswer");
    let app = fake_app(&sb, kernel::Document::new(), |frame| {
        unanswered_open(frame, Action::Reply)
    });
    refuses_until_a_document_is_named(&sb, &app);
}

/// The same when the client is the one that stops waiting: the app is still
/// working, and the connection stays open.
#[test]
#[ignore = "slow: waits out the 120 s client reply deadline"]
fn a_client_side_timeout_of_an_open_refuses_the_unnamed_commands() {
    let sb = Sandbox::new("silent");
    let app = fake_app(&sb, kernel::Document::new(), |frame| {
        unanswered_open(frame, |_| Action::Hold(json!({ "result": {} })))
    });
    refuses_until_a_document_is_named(&sb, &app);
}

/// A fake app's answers: `/m/slow.hew` gets what `no_answer` makes of a
/// timed-out error, and the host commands succeed.
fn unanswered_open(frame: &Value, no_answer: impl Fn(Value) -> Action) -> Option<Action> {
    let command = &frame["params"]["commands"][0];
    match command["method"].as_str().unwrap_or("") {
        "hew.doc.open" if command["params"]["path"] == "/m/slow.hew" => Some(no_answer(
            json!({ "error": { "code": -32003, "message": "timed out" } }),
        )),
        "hew.doc.attach" => Some(Action::Reply(json!({ "result": {
            "results": [{ "document": { "id": "doc_2" } }], "label": null } }))),
        "hew.doc.close" | "hew.doc.save" | "hew.doc.revert" => {
            Some(Action::Reply(json!({ "result": {} })))
        }
        _ => None,
    }
}

fn refuses_until_a_document_is_named(sb: &Sandbox, app: &FakeApp) {
    let mut mcp = Mcp::start(sb);
    let (tool, args) = transact("hew.doc.open", json!({ "path": "/m/slow.hew" }));
    mcp.call(tool, args);
    let sent = app.seen.lock().unwrap().len();

    for method in [
        "hew.doc.close",
        "hew.doc.save",
        "hew.doc.revert",
        "hew.doc.attach",
    ] {
        let (tool, args) = transact(method, json!({}));
        let reply = mcp.call(tool, args);
        assert!(
            reply.to_string().contains("unknown_document"),
            "{method}: {reply}"
        );
    }
    let seen = app.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), sent, "a command was sent: {seen:#?}");

    let (tool, args) = transact("hew.doc.attach", json!({ "document": "doc_2" }));
    let reply = mcp.call(tool, args);
    assert!(worked(&reply), "attach: {reply}");
    let (tool, args) = transact("hew.doc.save", json!({}));
    let reply = mcp.call(tool, args);
    assert!(worked(&reply), "save after attach: {reply}");
}
