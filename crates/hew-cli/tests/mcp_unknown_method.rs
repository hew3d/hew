//! D59: `hew_query` (and `hew_transact`) name a method the registry does not
//! know as unknown, with the dispatcher's own error code, instead of the
//! "only accepts read-only commands" message meant for a mutating command.
//! Through the MCP tool path (`McpServer::handle_line`), as an agent calls it.

use hew_cli::mcp::McpServer;
use serde_json::{Value, json};

/// The dispatcher's code for a method the registry does not hold
/// (`api::codes::METHOD_NOT_FOUND`, `crates/api/src/envelope.rs`).
const METHOD_NOT_FOUND: i64 = -32601;

fn tool_frame(server: &mut McpServer, id: u32, name: &str, arguments: Value) -> Value {
    let frame = json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call",
        "params": { "name": name, "arguments": arguments } });
    let line = server.handle_line(&frame.to_string()).unwrap();
    serde_json::from_str(&line).unwrap()
}

/// The error a tool call answered, as `(code, message)`: the frame's own
/// JSON-RPC error, or the command response's error inside a tool result
/// (either shape carries the dispatcher's answer).
fn answered_error(frame: &Value) -> Option<(i64, String)> {
    let error = frame.get("error").cloned().or_else(|| {
        let text = frame["result"]["content"][0]["text"].as_str()?;
        let inner: Value = serde_json::from_str(text).ok()?;
        inner.get("error").cloned()
    })?;
    Some((
        error["code"].as_i64()?,
        error["message"].as_str().unwrap_or_default().to_string(),
    ))
}

fn server_with_a_box() -> McpServer {
    let mut server = McpServer::new();
    let built = tool_frame(
        &mut server,
        1,
        "hew_transact",
        json!({ "commands": [
            { "method": "hew.sketch.draw_rect", "as": "r", "params": {
                "plane": { "ground": true },
                "corner_a": [0, 0, 0], "corner_b": [1, 1, 0] } },
            { "method": "hew.solid.extrude", "params": {
                "region": { "$ref": "r#/region_id" }, "distance": 1.0 } }
        ] }),
    );
    assert!(built.get("error").is_none(), "{built}");
    server
}

#[test]
fn hew_query_answers_an_unknown_method_as_unknown() {
    let mut server = server_with_a_box();
    let got = tool_frame(
        &mut server,
        2,
        "hew_query",
        json!({ "method": "hew.query.no_such_thing" }),
    );
    let (code, message) = answered_error(&got).unwrap_or_else(|| panic!("an error: {got}"));
    assert_eq!(code, METHOD_NOT_FOUND, "{got}");
    assert!(
        message.to_lowercase().contains("unknown method"),
        "{message}"
    );
    assert!(!message.contains("read-only"), "{message}");
    assert!(!message.contains("hew_transact"), "{message}");
}

#[test]
fn hew_query_explains_the_sdk_spelling_of_a_method() {
    let mut server = server_with_a_box();
    let got = tool_frame(
        &mut server,
        2,
        "hew_query",
        json!({ "method": "hew.api.query.occurrences" }),
    );
    let (code, message) = answered_error(&got).unwrap_or_else(|| panic!("an error: {got}"));
    assert_eq!(code, METHOD_NOT_FOUND, "{got}");
    assert!(
        message.to_lowercase().contains("unknown method"),
        "{message}"
    );
    assert!(message.contains("SDK"), "names the SDK spelling: {message}");
    assert!(message.contains("hew.query.occurrences"), "{message}");
    assert!(!message.contains("read-only"), "{message}");
}

#[test]
fn hew_query_still_answers_a_known_read_only_method() {
    let mut server = server_with_a_box();
    let got = tool_frame(
        &mut server,
        2,
        "hew_query",
        json!({ "method": "hew.query.occurrences" }),
    );
    assert!(answered_error(&got).is_none(), "{got}");
}

#[test]
fn hew_query_still_sends_a_mutating_method_to_hew_transact() {
    let mut server = server_with_a_box();
    let got = tool_frame(
        &mut server,
        2,
        "hew_query",
        json!({ "method": "hew.solid.extrude" }),
    );
    let (code, message) = answered_error(&got).unwrap_or_else(|| panic!("an error: {got}"));
    assert_eq!(code, -32602, "{got}");
    assert!(
        message.contains("only accepts read-only commands"),
        "{message}"
    );
    assert!(message.contains("hew_transact"), "{message}");
}

/// The traced claim was that `hew_transact` shares the fault. Its unknown
/// method is caught by the transaction's static pass, which already says
/// "unknown method"; this pins that it keeps doing so.
#[test]
fn hew_transact_answers_an_unknown_method_as_unknown() {
    let mut server = server_with_a_box();
    for method in ["hew.query.no_such_thing", "hew.api.query.occurrences"] {
        let got = tool_frame(
            &mut server,
            2,
            "hew_transact",
            json!({ "commands": [{ "method": method, "params": {} }] }),
        );
        let text = got.to_string();
        assert!(text.contains("unknown method"), "{method}: {got}");
        assert!(!text.contains("only accepts read-only"), "{method}: {got}");
    }
}
