//! The view mirrors after a plugin command whose commit the kernel refuses.

use serde_json::{Value, json};
use wasm_api::Scene;

fn call(method: &str, params: Value) -> String {
    json!({"jsonrpc":"2.0","id":7,"method":method,"params":params}).to_string()
}

fn ok_reply(tagged: Option<String>) -> Value {
    let v: Value = serde_json::from_str(&tagged.expect("an answer")).unwrap();
    let r: Value = serde_json::from_str(v["reply"].as_str().expect("a reply")).unwrap();
    assert!(r.get("error").is_none(), "{r}");
    r["result"].clone()
}

fn rect(x: f64) -> String {
    call(
        "hew.sketch.draw_rect",
        json!({"plane":{"ground":true},"corner_a":[x,0.0,0.0],"corner_b":[x + 1.0,1.0,0.0]}),
    )
}

fn cube(scene: &mut Scene) -> u64 {
    let sketch = scene.begin_ground_sketch().unwrap();
    let mut region = None;
    for (ax, ay, bx, by) in [
        (0.0, 0.0, 1.0, 0.0),
        (1.0, 0.0, 1.0, 1.0),
        (1.0, 1.0, 0.0, 1.0),
        (0.0, 1.0, 0.0, 0.0),
    ] {
        let r = scene
            .sketch_add_segment(sketch, ax, ay, 0.0, bx, by, 0.0)
            .unwrap();
        if let Some(&id) = r.regions_created().first() {
            region = Some(id);
        }
    }
    scene.extrude_region(sketch, region.unwrap(), 1.0).unwrap()
}

/// Finding D-06: when ending a command restores the document, the selection
/// and isolation its frames set must go back with it, and the app be told.
#[test]
fn a_command_whose_commit_is_refused_leaves_the_selection_and_isolation_as_before() {
    let mut scene = Scene::new();
    scene
        .register_plugin_commands(
            "com.example.parts",
            r#"[{"id":"cut","class":"mutating","summary":"Cuts.","label":"Cut","permission":"model.write"}]"#,
        )
        .unwrap();
    let conn = scene.api_connection_open();
    ok_reply(scene.api_dispatch(conn, &call("hew.meta.hello", json!({"protocol":1}))));
    ok_reply(scene.api_dispatch(conn, &call("hew.doc.attach", json!({}))));
    let a = cube(&mut scene);
    let id = scene.object_public_ids(vec![a]).remove(0);

    let tagged = scene
        .api_dispatch(conn, &call("com.example.parts.cut", json!({})))
        .unwrap();
    let v: Value = serde_json::from_str(&tagged).unwrap();
    let forward = v["pending"]["token"].as_u64().expect("forwarded");
    let token = scene.compound_begin(conn, forward).unwrap();

    for frame in [
        rect(3.0),
        call("hew.selection.set", json!({"ids":[id]})),
        call("hew.view.isolate", json!({"ids":[id]})),
        // Undoing its own work disturbs the history the command will commit.
        call("hew.history.undo", json!({})),
    ] {
        ok_reply(scene.api_dispatch_in_forward(conn, forward, &frame));
        scene.take_pending_view_directives();
    }

    // A commit that succeeds keeps what the command selected.
    if let Err(e) = scene.compound_end(token) {
        let directives = scene.take_pending_view_directives();
        let selection = ok_reply(scene.api_dispatch(conn, &call("hew.selection.get", json!({}))));
        let hidden = ok_reply(scene.api_dispatch(conn, &call("hew.view.hidden", json!({}))));
        assert!(
            !selection.to_string().contains(&id) && !hidden.to_string().contains(&id),
            "refused ({e}) and restored, but the view still shows the command's \
             state: selection {selection}, hidden {hidden}, directives {directives}"
        );
    }
}
