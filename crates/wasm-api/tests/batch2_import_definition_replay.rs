//! A live transaction that imports a definition and places it is recorded
//! as its whole frame and replays to the same document.

use serde_json::{Value, json};
use wasm_api::Scene;

fn dispatch(scene: &mut Scene, conn: u32, method: &str, params: Value) -> Value {
    let frame = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    let reply = scene
        .api_dispatch(conn, &frame.to_string())
        .expect("a request gets a reply");
    // `api_dispatch` tags its answer: `{"reply": "<response frame>"}`.
    let tagged: Value = serde_json::from_str(&reply).unwrap();
    let reply = tagged["reply"].as_str().expect("not forwarded");
    let reply: Value = serde_json::from_str(reply).unwrap();
    assert!(
        reply.get("error").is_none(),
        "{}",
        reply.to_string().chars().take(600).collect::<String>()
    );
    reply["result"].clone()
}

#[test]
fn a_live_import_and_place_transaction_replays() {
    let stl = include_bytes!("../../../app/e2e/fixtures/stl/cube_open.stl");
    let mut scene = Scene::new();
    scene.start_recording();
    let conn = scene.api_connection_open();
    dispatch(&mut scene, conn, "hew.meta.hello", json!({ "protocol": 1 }));
    dispatch(&mut scene, conn, "hew.doc.attach", json!({}));
    let commands = json!({ "commands": [
        { "method": "hew.component.import_definition", "as": "imp", "params": {
            "format": "stl", "units": "mm", "name": "Cube",
            "bytes_base64": api::commands::doc::encode_base64(stl) } },
        { "method": "hew.component.place",
          "params": { "component": { "$ref": "imp#/definition" } } },
    ] });
    let result = dispatch(&mut scene, conn, "hew.doc.transact", commands);
    assert_eq!(result["results"][0]["reused"], json!(false));
    scene.stop_recording();
    let golden = scene.state_hash();
    let saved = scene.save();
    let recording = scene.take_recording();

    let mut replayed = Scene::new();
    assert_eq!(replayed.replay(&recording).unwrap(), golden);
    assert_eq!(replayed.save(), saved);
}
