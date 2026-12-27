//! `hew.tag.assign` with a tag the document has not seen registers it, so
//! the tag is listed (`hew.query.scene`'s `tags`) and can be deleted, the
//! same as after `hew.tag.create` followed by `hew.tag.assign`. Like
//! `hew.tag.create`, the registration takes no undo entry: undo removes
//! the node's tag and the document keeps the tag itself.

use api::{Connection, DispatchOutcome, Grant, NoHost, Request, RequestId};
use kernel::{Document, EntityRef, NodeId, Plane, Point3};
use serde_json::{Value, json};

static REGISTRY: std::sync::LazyLock<api::Registry> =
    std::sync::LazyLock::new(api::Registry::protocol_1);

/// A document holding one box, with the box's public id.
fn box_doc() -> (Document, NodeId, String) {
    let mut doc = Document::new();
    let ground = Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .unwrap();
    let sketch = doc.add_sketch(ground);
    let c = [
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(1.0, 1.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ];
    let s = doc.sketch_mut(sketch).unwrap();
    for k in 0..4 {
        s.add_segment(c[k], c[(k + 1) % 4]).unwrap();
    }
    let region = doc.extrudable_regions(sketch).unwrap()[0];
    let object = doc.extrude_region(sketch, region, 1.0).unwrap().0;
    let entity = EntityRef::Object(object);
    let public = api::ids::public_id(&entity, doc.sid_of(&entity).unwrap());
    (doc, NodeId::Object(object), public)
}

/// Runs one command on a fresh connection and returns its own result.
fn call(doc: &mut Document, method: &str, params: Value) -> Value {
    let mut conn = Connection::new(Grant::core(), "tags").with_strict_refusals();
    for (id, (m, p)) in [
        ("hew.meta.hello", json!({ "protocol": 1 })),
        ("hew.doc.attach", json!({})),
        (method, params),
    ]
    .into_iter()
    .enumerate()
    {
        let req = Request {
            document: None,
            jsonrpc: "2.0".into(),
            id: Some(RequestId::Number(id as i64)),
            method: m.to_string(),
            params: Some(p),
        };
        let DispatchOutcome::Reply(r) = conn.dispatch(&REGISTRY, doc, &mut NoHost, req) else {
            panic!("{m} replies");
        };
        assert!(r.error.is_none(), "{m}: {:?}", r.error);
        if m == method {
            let result = r.result.expect("a successful reply carries a result");
            // A model-mutating command answers inside the transaction
            // envelope.
            return result
                .get("results")
                .and_then(|list| list.get(0))
                .cloned()
                .unwrap_or(result);
        }
    }
    unreachable!()
}

fn listed_tags(doc: &mut Document) -> Vec<Value> {
    call(doc, "hew.query.scene", json!({}))["tags"]
        .as_array()
        .expect("the scene lists tags")
        .iter()
        .map(|tag| tag["path"].clone())
        .collect()
}

#[test]
fn a_first_assignment_lists_the_tag() {
    let (mut doc, _, id) = box_doc();
    call(
        &mut doc,
        "hew.tag.assign",
        json!({ "id": id, "path": ["Structure", "Roof"] }),
    );
    assert_eq!(listed_tags(&mut doc), [json!(["Structure", "Roof"])]);
}

#[test]
fn a_first_assignment_leaves_a_tag_that_can_be_deleted() {
    let (mut doc, node, id) = box_doc();
    call(
        &mut doc,
        "hew.tag.assign",
        json!({ "id": id, "path": ["Structure"] }),
    );
    call(&mut doc, "hew.tag.delete", json!({ "path": ["Structure"] }));
    assert!(doc.node_tags(node).is_empty());
    assert!(listed_tags(&mut doc).is_empty());
}

#[test]
fn a_first_assignment_undoes_like_create_then_assign() {
    let (base, node, id) = box_doc();
    base.save();
    let mut explicit = base.clone();
    let mut implicit = base;
    let assign = json!({ "id": id, "path": ["Structure"] });

    call(
        &mut explicit,
        "hew.tag.create",
        json!({ "path": ["Structure"] }),
    );
    call(&mut explicit, "hew.tag.assign", assign.clone());
    call(&mut implicit, "hew.tag.assign", assign);
    assert_eq!(implicit.undo_depth(), explicit.undo_depth());
    assert!(implicit.save() == explicit.save(), "saved bytes differ");

    explicit.undo().unwrap();
    implicit.undo().unwrap();
    assert!(implicit.node_tags(node).is_empty());
    assert_eq!(listed_tags(&mut implicit), [json!(["Structure"])]);
    assert!(
        implicit.save() == explicit.save(),
        "saved bytes differ after undo"
    );
}
