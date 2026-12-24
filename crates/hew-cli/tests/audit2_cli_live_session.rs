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
#[ignore = "finding B-14: held, a reconnect can act on the wrong document"]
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
