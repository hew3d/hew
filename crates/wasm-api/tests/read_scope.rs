//! The read scope on a plugin's connection, through the preview build's two
//! `Scene` methods (docs/agents/PLUGINS.md "Compounds"): while a plugin
//! serves a read-only command, its calls cannot change the document model.
//! The methods exist only in a preview build; `preview-features.json` names
//! them, and the production artifact check holds them out.

#![cfg(hew_preview)]

use serde_json::{Value, json};
use wasm_api::Scene;

const PLUGIN: &str = "com.example.web";

fn reply(scene: &mut Scene, conn: u32, frame: &Value) -> Value {
    let tagged = scene
        .api_dispatch(conn, &frame.to_string())
        .expect("answers");
    inner(&tagged)
}

/// The response inside a tagged dispatch answer.
fn inner(tagged: &str) -> Value {
    let v: Value = serde_json::from_str(tagged).expect("tagged JSON");
    serde_json::from_str(v["reply"].as_str().expect("a reply")).expect("a response")
}

fn call(id: u32, method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
}

/// A write that records an undo entry: a rectangle on the ground, each id
/// in its own place.
fn draw(id: u32) -> Value {
    let x = f64::from(id) * 3.0;
    call(
        id,
        "hew.sketch.draw_rect",
        json!({"plane":{"ground":true},"corner_a":[x,0.0,0.0],"corner_b":[x + 1.0,1.0,0.0]}),
    )
}

fn attach(scene: &mut Scene, conn: u32) {
    for frame in [
        call(0, "hew.meta.hello", json!({"protocol":1})),
        call(1, "hew.doc.attach", json!({})),
    ] {
        let r = reply(scene, conn, &frame);
        assert!(r.get("error").is_none(), "{r}");
    }
}

/// The grant the host builds for the plugin, as a connection takes it.
fn plugin_grant() -> String {
    json!({"ceiling":"core","permissions":["model.read","model.write"],"plugin":PLUGIN,"app":null,"document":"doc_1"})
        .to_string()
}

/// A scene with the plugin's commands, a first-party caller and the
/// plugin's own connection, both attached.
fn session() -> (Scene, u32, u32) {
    let mut scene = Scene::new();
    scene
        .register_plugin_commands(
            PLUGIN,
            r#"[{"id":"look","class":"read_only","summary":"Looks."},
                {"id":"cut","class":"mutating","summary":"Cuts.","label":"Cut"}]"#,
        )
        .expect("registers");
    let caller = scene.api_connection_open();
    attach(&mut scene, caller);
    let grant = plugin_grant();
    let plugin = scene.api_plugin_connection_open(&grant).expect("opens");
    attach(&mut scene, plugin);
    (scene, caller, plugin)
}

fn forward(scene: &mut Scene, caller: u32, id: u32, local: &str) -> u64 {
    let tagged = scene
        .api_dispatch(
            caller,
            &call(id, &format!("{PLUGIN}.{local}"), json!({})).to_string(),
        )
        .expect("answers");
    let v: Value = serde_json::from_str(&tagged).unwrap();
    v["pending"]["token"].as_u64().expect("forwarded")
}

fn refused_read_only(r: &Value) {
    assert_eq!(r["error"]["code"], -32001, "{r}");
    assert_eq!(
        r["error"]["data"],
        json!({"refusal":"read_only_forward"}),
        "{r}"
    );
}

fn ok(r: &Value) {
    assert!(r.get("error").is_none(), "{r}");
}

fn scene_query(scene: &mut Scene, conn: u32) -> Value {
    let r = reply(scene, conn, &call(900, "hew.query.scene", json!({})));
    ok(&r);
    r["result"].clone()
}

#[test]
fn a_read_only_commands_write_is_refused_and_the_document_is_unchanged() {
    let (mut scene, caller, plugin) = session();
    // Something to undo, so a refused undo is the scope's doing.
    ok(&reply(&mut scene, caller, &draw(2)));
    let before = scene_query(&mut scene, caller);

    let token = forward(&mut scene, caller, 3, "look");
    scene
        .api_connection_begin_read_scope(plugin)
        .expect("opens");

    refused_read_only(&reply(&mut scene, plugin, &draw(10)));
    refused_read_only(&reply(
        &mut scene,
        plugin,
        &call(
            11,
            "hew.doc.transact",
            json!({"commands":[{"method":"hew.guide.point","params":{"point":[0,0,0]}}]}),
        ),
    ));
    refused_read_only(&reply(
        &mut scene,
        plugin,
        &call(12, &format!("{PLUGIN}.cut"), json!({})),
    ));
    // Reading still works, and nothing changed.
    assert_eq!(scene_query(&mut scene, plugin), before);

    scene.api_connection_end_read_scope(plugin).expect("closes");
    let done = scene
        .api_complete_forward(caller, token, r#"{"ok":{}}"#)
        .expect("completes");
    assert!(!done.contains("\"error\""), "{done}");
    ok(&reply(&mut scene, plugin, &draw(13)));
    assert_ne!(scene_query(&mut scene, plugin), before);
}

#[test]
fn the_scope_is_the_one_connections() {
    let (mut scene, caller, plugin) = session();
    scene
        .api_connection_begin_read_scope(plugin)
        .expect("opens");
    ok(&reply(&mut scene, caller, &draw(2)));
    refused_read_only(&reply(&mut scene, plugin, &draw(3)));
}

#[test]
fn a_closed_connection_takes_its_scope_with_it_and_an_unknown_one_is_refused() {
    let (mut scene, _caller, plugin) = session();
    scene
        .api_connection_begin_read_scope(plugin)
        .expect("opens");
    scene.api_connection_close(plugin);
    assert!(scene.api_connection_begin_read_scope(plugin).is_err());
    assert!(scene.api_connection_begin_read_scope(9_999).is_err());
    let grant = plugin_grant();
    let next = scene.api_plugin_connection_open(&grant).expect("opens");
    attach(&mut scene, next);
    ok(&reply(&mut scene, next, &draw(4)));
}

/// While a mutating command of the same plugin holds the document, the host
/// lifts the scope and takes it back afterwards: both methods run during a
/// compound, and the command commits as one undo entry.
#[test]
fn the_scope_lifts_and_returns_around_a_mutating_command() {
    let (mut scene, caller, plugin) = session();
    let _look = forward(&mut scene, caller, 2, "look");
    scene
        .api_connection_begin_read_scope(plugin)
        .expect("opens");

    let cut = forward(&mut scene, caller, 3, "cut");
    let compound = scene.compound_begin(caller, cut).expect("opens");
    assert!(scene.busy());
    scene
        .api_connection_end_read_scope(plugin)
        .expect("lifts while the document is held");
    let tagged = scene
        .api_dispatch_in_forward(plugin, cut, &draw(10).to_string())
        .expect("answers");
    ok(&inner(&tagged));
    scene
        .api_connection_begin_read_scope(plugin)
        .expect("opens while the document is held");
    scene
        .api_connection_end_read_scope(plugin)
        .expect("closes while the document is held");
    let ended: Value = serde_json::from_str(&scene.compound_end(compound).expect("ends")).unwrap();
    assert_eq!(ended["committed"], true, "{ended}");

    scene
        .api_connection_begin_read_scope(plugin)
        .expect("taken back");
    refused_read_only(&reply(&mut scene, plugin, &draw(11)));
    scene.api_connection_end_read_scope(plugin).expect("closes");
    ok(&reply(&mut scene, plugin, &draw(12)));
}
