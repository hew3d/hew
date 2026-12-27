//! Audit reproductions: commands that answer ok while losing or
//! mis-applying what the caller asked for.

mod common;

use common::*;
use kernel::{Document, EntityRef};
use serde_json::{Value, json};

fn ok(s: &mut Session, method: &str, params: Value) -> Value {
    let r = s.dispatch(method, params);
    assert!(r.error.is_none(), "{method}: {:?}", r.error);
    let result = r.result.unwrap_or(Value::Null);
    match result.get("results") {
        Some(inner) => inner[0].clone(),
        None => result,
    }
}

fn text(v: &Value) -> String {
    v.as_str()
        .unwrap_or_else(|| panic!("a string, not {v}"))
        .to_string()
}

fn ground() -> Value {
    json!({ "ground": true })
}

/// A box from `(x, 0)` with the given size; returns its public object id.
fn add_box(s: &mut Session, x: f64, size: f64) -> String {
    let drawn = ok(
        s,
        "hew.sketch.draw_rect",
        json!({ "plane": ground(), "corner_a": [x, 0.0, 0.0], "corner_b": [x + size, size, 0.0] }),
    );
    let made = ok(
        s,
        "hew.solid.extrude",
        json!({ "region": drawn["region_id"], "distance": size }),
    );
    text(&made["object_id"])
}

fn entity(doc: &Document, id: &str) -> EntityRef {
    api::IdResolver::new(doc)
        .resolve(id)
        .unwrap_or_else(|| panic!("{id} resolves"))
}

fn min_x(doc: &Document, object: &str) -> f64 {
    let EntityRef::Object(o) = entity(doc, object) else {
        panic!("{object} is an object")
    };
    doc.object(o)
        .unwrap()
        .vertices()
        .values()
        .map(|v| v.position.x)
        .fold(f64::MAX, f64::min)
}

/// Finding C-03: a region id kept from before an edit of its sketch must go
/// on naming the same shape.
#[test]
#[ignore = "finding C-03: held, see the audit findings"]
fn a_region_id_still_names_its_shape_after_another_shape_is_deleted() {
    let mut s = Session::new();
    let first = ok(
        &mut s,
        "hew.sketch.draw_rect",
        json!({ "plane": ground(), "corner_a": [0.0, 0.0, 0.0], "corner_b": [1.0, 1.0, 0.0] }),
    );
    let sketch = text(&first["sketch"]);
    let mut kept = Vec::new();
    for x in [3.0, 6.0] {
        let drawn = ok(
            &mut s,
            "hew.sketch.draw_rect",
            json!({ "plane": { "sketch": sketch }, "corner_a": [x, 0.0, 0.0], "corner_b": [x + 1.0, 1.0, 0.0] }),
        );
        kept.push(text(&drawn["region_id"]));
    }
    let units = ok(
        &mut s,
        "hew.sketch.units",
        json!({ "plane": { "sketch": sketch } }),
    );
    let doomed = units["regions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| {
            r["outer"]
                .to_string()
                .parse::<Value>()
                .map(|ring| {
                    ring.as_array()
                        .unwrap()
                        .iter()
                        .all(|p| p[0].as_f64().unwrap() < 2.0)
                })
                .unwrap()
        })
        .expect("the first rectangle's region")["key"]
        .clone();
    ok(
        &mut s,
        "hew.sketch.delete",
        json!({ "plane": { "sketch": sketch }, "units": [doomed] }),
    );
    let made = ok(
        &mut s,
        "hew.solid.extrude",
        json!({ "region": kept[0], "distance": 1.0 }),
    );
    let x = min_x(&s.doc, &text(&made["object_id"]));
    assert!(
        (x - 3.0).abs() < 1e-6,
        "the id of the rectangle at x=3 extruded the one at x={x}"
    );
}

/// Finding C-05: whatever a huge move of a component instance answers, the
/// saved file must still open.
#[test]
fn a_document_with_a_very_far_moved_instance_still_reopens() {
    let mut s = Session::new();
    let b = add_box(&mut s, 0.0, 1.0);
    let made = ok(&mut s, "hew.component.create", json!({ "members": [b] }));
    let instance = text(&made["instance"]);
    for _ in 0..2 {
        s.dispatch(
            "hew.entity.move",
            json!({ "ids": [instance], "translation": [1e308, 0.0, 0.0] }),
        );
    }
    let loaded = Document::load(&s.doc.save());
    assert!(
        loaded.is_ok(),
        "the saved document does not reopen: {:?}",
        loaded.err()
    );
}

/// Finding C-07: a camera given to `scenes.update` is stored on the Scene.
#[test]
fn updating_a_scene_with_a_camera_stores_the_camera() {
    let mut s = Session::new();
    let scene = ok(&mut s, "hew.scenes.add", json!({}));
    ok(
        &mut s,
        "hew.scenes.update",
        json!({ "id": scene["id"], "camera": { "eye": [3.0, 3.0, 3.0], "target": [0.0, 0.0, 0.0] } }),
    );
    let got = ok(&mut s, "hew.scenes.list", json!({}));
    assert!(
        got.to_string().contains("\"eye\""),
        "update answered ok and the Scene has no camera: {got}"
    );
}

/// Finding C-11: leaving `material` out must not silently remove the paint.
#[test]
fn painting_without_naming_a_material_does_not_remove_the_paint() {
    for method in ["hew.material.paint", "hew.material.set_default"] {
        let mut s = Session::new();
        let b = add_box(&mut s, 0.0, 1.0);
        let oak = ok(
            &mut s,
            "hew.material.create",
            json!({ "name": "Oak", "color": [180, 140, 90] }),
        );
        ok(
            &mut s,
            "hew.material.paint",
            json!({ "id": b, "material": oak["material"] }),
        );
        let EntityRef::Object(o) = entity(&s.doc, &b) else {
            panic!("an object")
        };
        let painted = s.doc.object(o).unwrap().default_material();
        assert!(painted.is_some());
        let r = s.dispatch(method, json!({ "id": b }));
        let after = s.doc.object(o).unwrap().default_material();
        assert_eq!(
            after, painted,
            "{method} with no material removed the paint (error: {:?})",
            r.error
        );
    }
}

/// Finding C-15: a `pose` key is applied or reported, never dropped.
#[test]
fn placing_a_component_does_not_drop_part_of_the_pose() {
    let mut s = Session::new();
    let b = add_box(&mut s, 0.0, 1.0);
    let made = ok(&mut s, "hew.component.create", json!({ "members": [b] }));
    let r = s.dispatch(
        "hew.component.place",
        json!({ "component": made["component"], "pose": { "translation": [5.0, 0.0, 0.0], "scale": [2.0, 2.0, 2.0] } }),
    );
    if r.error.is_none() {
        let id = text(&r.result.unwrap()["results"][0]["instance"]);
        let EntityRef::Instance(i) = entity(&s.doc, &id) else {
            panic!("an instance")
        };
        let m = s.doc.instance_pose(i).unwrap().to_affine();
        assert!(
            m.iter().any(|&v| (v - 2.0).abs() < 1e-9),
            "place answered ok and ignored \"scale\": pose {m:?}"
        );
    }
}

/// Finding C-16: making sure a tag exists does not show a hidden one.
#[test]
fn creating_an_existing_hidden_tag_leaves_it_hidden() {
    let mut s = Session::new();
    ok(
        &mut s,
        "hew.tag.create",
        json!({ "path": ["Walls"], "hidden": true }),
    );
    s.dispatch("hew.tag.create", json!({ "path": ["Walls"] }));
    let hidden = s
        .doc
        .tag_meta()
        .find(|(p, _)| *p == ["Walls".to_string()])
        .map(|(_, h)| h);
    assert_eq!(hidden, Some(true), "the hidden tag was shown again");
}

fn base64(bytes: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(A[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Finding C-18: the `name` given to `library.insert` is not dropped when
/// the item has several top-level parts.
#[test]
#[ignore = "finding C-18: held, see the audit findings"]
fn inserting_a_two_part_item_under_a_name_keeps_the_name() {
    let mut item = Session::new();
    add_box(&mut item, 0.0, 1.0);
    add_box(&mut item, 3.0, 1.0);
    let bytes = item.doc.save();

    let mut s = Session::new();
    let r = s.dispatch(
        "hew.library.insert",
        json!({ "bytes_base64": base64(&bytes), "name": "Workbench" }),
    );
    if r.error.is_none() {
        let scene = ok(&mut s, "hew.query.scene", json!({}));
        assert!(
            scene.to_string().contains("Workbench"),
            "insert answered ok and the name is nowhere: {scene}"
        );
    }
}

/// Finding C-20: the id of a deleted object is not handed to a new one
/// after save and reload.
#[test]
#[ignore = "finding C-20: a documented limit (HEW_API.md section 5.1), not planned to change"]
fn a_deleted_objects_id_is_not_reissued_after_reload() {
    let mut s = Session::new();
    add_box(&mut s, 0.0, 1.0);
    let gone = add_box(&mut s, 3.0, 1.0);
    ok(&mut s, "hew.entity.delete", json!({ "id": gone }));

    let mut reopened = Session::new();
    reopened.doc = Document::load(&s.doc.save()).expect("reopens");
    let fresh = add_box(&mut reopened, 6.0, 1.0);
    assert_ne!(fresh, gone, "a new object took the deleted object's id");
}

/// Finding C-21: an attribute value may hold a `$ref` key, as JSON Schema
/// data does.
#[test]
fn an_attribute_value_with_a_dollar_ref_key_can_be_written() {
    let mut s = Session::new();
    let b = add_box(&mut s, 0.0, 1.0);
    let value = json!({ "$ref": "#/defs/door" });
    ok(
        &mut s,
        "hew.attr.set",
        json!({ "target": b, "ns": "com.example", "key": "schema", "value": value }),
    );
    let got = ok(
        &mut s,
        "hew.attr.get",
        json!({ "target": b, "ns": "com.example" }),
    );
    assert!(got.to_string().contains("#/defs/door"), "{got}");
}

/// The value of one attribute key.
fn stored(s: &mut Session, target: &Value) -> Value {
    ok(
        s,
        "hew.attr.get",
        json!({ "target": target, "ns": "com.example" }),
    )
}

/// A label from an earlier command as a whole attribute value is still a
/// reference; anything else in an attribute value is data, stored as sent.
#[test]
fn an_attribute_value_is_a_reference_only_as_a_whole() {
    let mut s = Session::new();
    let b = add_box(&mut s, 0.0, 1.0);
    let set =
        |value: &Value| json!({ "target": b, "ns": "com.example", "key": "k", "value": value });
    let data = [
        json!({ "$ref": "#/defs/door" }),
        json!({ "$ref": "g" }),
        json!({ "$ref": 7 }),
        json!({ "$ref": "nobody#/group" }),
        json!({ "$ref": "g#/group", "title": "Door" }),
        json!({ "$face": "g#top" }),
        json!({ "properties": { "door": { "$ref": "g#/group" } }, "list": [{ "$face": "x" }] }),
    ];
    for value in &data {
        ok(&mut s, "hew.attr.set", set(value));
        assert_eq!(stored(&mut s, &json!(b))["com.example"]["k"], *value);
        ok(
            &mut s,
            "hew.doc.transact",
            json!({ "commands": [
                { "method": "hew.group.create", "as": "g", "params": { "members": [b] } },
                { "method": "hew.attr.set", "params": set(value) },
            ] }),
        );
        assert_eq!(
            stored(&mut s, &json!(b))["com.example"]["k"],
            *value,
            "in a transaction"
        );
        ok(&mut s, "hew.history.undo", json!({}));
    }

    // The whole value naming an earlier command is that command's value.
    let r = s.dispatch(
        "hew.doc.transact",
        json!({ "commands": [
            { "method": "hew.group.create", "as": "g", "params": { "members": [b] } },
            { "method": "hew.attr.set", "params": set(&json!({ "$ref": "g#/group" })) },
        ] }),
    );
    let group = r.result.expect("runs")["results"][0]["group"].clone();
    assert!(group.is_string());
    assert_eq!(stored(&mut s, &json!(b))["com.example"]["k"], group);

    // The other parameters keep the static check, and a pointer that names
    // nothing still refuses.
    let r = s.dispatch(
        "hew.attr.set",
        json!({ "target": { "$ref": "g#/group" }, "ns": "com.example", "key": "k", "value": 1 }),
    );
    assert_eq!(r.error.expect("rejected").code, -32602);
    let r = s.dispatch(
        "hew.doc.transact",
        json!({ "commands": [
            { "method": "hew.group.create", "as": "g", "params": { "members": [b] } },
            { "method": "hew.attr.set", "params": set(&json!({ "$ref": "g#/nothing" })) },
        ] }),
    );
    let data = r.error.expect("refused").data.expect("data");
    assert_eq!(data["refusal"], "ref_resolution_failed");
}

/// Leaving `material` out is an invalid call; an explicit `null` unpaints.
#[test]
fn only_an_explicit_null_material_unpaints() {
    for method in ["hew.material.paint", "hew.material.set_default"] {
        let mut s = Session::new();
        let b = add_box(&mut s, 0.0, 1.0);
        let oak = ok(
            &mut s,
            "hew.material.create",
            json!({ "name": "Oak", "color": [180, 140, 90] }),
        );
        ok(
            &mut s,
            method,
            json!({ "id": b, "material": oak["material"] }),
        );
        let e = s
            .dispatch(method, json!({ "id": b }))
            .error
            .expect("rejected");
        assert_eq!(e.code, -32602);
        assert!(e.message.contains("material"), "{}", e.message);
        ok(&mut s, method, json!({ "id": b, "material": null }));
        let EntityRef::Object(o) = entity(&s.doc, &b) else {
            panic!("an object")
        };
        assert_eq!(s.doc.object(o).unwrap().default_material(), None);
    }
}

/// A pose object takes `translation` and nothing else.
#[test]
fn a_pose_object_with_an_unknown_key_is_invalid() {
    let mut s = Session::new();
    let b = add_box(&mut s, 0.0, 1.0);
    let made = ok(&mut s, "hew.component.create", json!({ "members": [b] }));
    for key in ["rotation", "scale", "translate"] {
        let mut pose = json!({ "translation": [5.0, 0.0, 0.0] });
        pose[key] = json!([2.0, 2.0, 2.0]);
        let e = s
            .dispatch(
                "hew.component.place",
                json!({ "component": made["component"], "pose": pose }),
            )
            .error
            .expect("rejected");
        assert_eq!(e.code, -32602);
        assert!(e.message.contains(key), "{}", e.message);
    }
    ok(
        &mut s,
        "hew.component.place",
        json!({ "component": made["component"], "pose": { "translation": [5.0, 0.0, 0.0] } }),
    );
}

/// Moving or copying a placement past the largest float refuses `singular`
/// and changes nothing.
#[test]
fn a_placement_never_takes_an_infinite_pose() {
    let mut s = Session::new();
    let b = add_box(&mut s, 0.0, 1.0);
    let made = ok(&mut s, "hew.component.create", json!({ "members": [b] }));
    let instance = text(&made["instance"]);
    let far = json!([1e308, 0.0, 0.0]);
    ok(
        &mut s,
        "hew.entity.move",
        json!({ "ids": [instance], "translation": far }),
    );
    let before = s.doc.save();
    for params in [
        json!({ "ids": [instance], "translation": far }),
        json!({ "ids": [instance], "translation": far, "copy": {} }),
        json!({ "ids": [instance], "copy": { "grid": [{ "count": 2, "step": far }] } }),
    ] {
        let e = s
            .dispatch("hew.entity.move", params.clone())
            .error
            .unwrap_or_else(|| panic!("{params} answered ok"));
        assert_eq!(e.data.expect("data")["refusal"], "singular", "{params}");
        assert_eq!(s.doc.save(), before, "{params} changed the document");
    }
}
