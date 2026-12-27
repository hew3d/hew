//! `hew.component.create` with `place: false`: the members become the
//! definition and no instance stands in for them.

use api::{Connection, DispatchOutcome, Grant, NoHost, Request, RequestId, Response, codes};
use kernel::{Document, EntityRef, NodeId};
use serde_json::{Value, json};

static REGISTRY: std::sync::LazyLock<api::Registry> =
    std::sync::LazyLock::new(api::Registry::protocol_1);

const CREATE: &str = "hew.component.create";

struct Spec {
    conn: Connection,
    doc: Document,
    next: i64,
}

impl Spec {
    fn new() -> Spec {
        let mut s = Spec {
            conn: Connection::new(Grant::core(), "test").with_strict_refusals(),
            doc: Document::new(),
            next: 0,
        };
        s.ok("hew.meta.hello", json!({ "protocol": 1 }));
        s.ok("hew.doc.attach", json!({}));
        s
    }

    fn call(&mut self, method: &str, params: Value) -> Response {
        self.next += 1;
        let request = Request {
            document: None,
            jsonrpc: "2.0".to_string(),
            id: Some(RequestId::Number(self.next)),
            method: method.to_string(),
            params: Some(params),
        };
        let DispatchOutcome::Reply(r) =
            self.conn
                .dispatch(&REGISTRY, &mut self.doc, &mut NoHost, request)
        else {
            panic!("{method} replies")
        };
        r
    }

    /// The command's own result, inside its envelope when it has one.
    fn ok(&mut self, method: &str, params: Value) -> Value {
        let r = self.call(method, params);
        assert!(r.error.is_none(), "{method} refused: {:?}", r.error);
        let v = r.result.expect("a result");
        match v.get("results") {
            Some(results) => results[0].clone(),
            None => v,
        }
    }

    /// [`Spec::ok`] that also pins one undo entry, byte-identical undo, and
    /// a redo.
    fn ok_one_undo(&mut self, method: &str, params: Value) -> Value {
        let before = self.doc.save();
        let depth = self.doc.undo_depth();
        let result = self.ok(method, params);
        assert_eq!(self.doc.undo_depth(), depth + 1, "{method}: one entry");
        self.doc.undo().expect("undo");
        assert_eq!(self.doc.save(), before, "{method}: undo is byte-identical");
        self.doc.redo().expect("redo");
        result
    }

    fn a_box(&mut self, x: f64) -> String {
        let r = self.call(
            "hew.doc.transact",
            json!({ "commands": [
                { "method": "hew.sketch.draw_rect", "as": "r", "params": {
                    "plane": { "ground": true },
                    "corner_a": [x, 0.0, 0.0], "corner_b": [x + 1.0, 1.0, 0.0] } },
                { "method": "hew.solid.extrude", "params": {
                    "region": { "$ref": "r#/region_id" }, "distance": 1.0 } }
            ] }),
        );
        assert!(r.error.is_none(), "box: {:?}", r.error);
        r.result.expect("result")["results"][1]["object_id"]
            .as_str()
            .expect("id")
            .to_string()
    }

    fn object(&self, public: &str) -> kernel::ObjectId {
        match api::IdResolver::new(&self.doc).resolve(public) {
            Some(EntityRef::Object(o)) => o,
            other => panic!("{public} is no object: {other:?}"),
        }
    }

    fn entity(&mut self, id: &str) -> Value {
        self.ok("hew.query.entity", json!({ "id": id }))
    }
}

/// The result of a `place: false` create: a component and no instance.
fn component_only(result: &Value) -> String {
    assert!(result.get("instance").is_none(), "{result}");
    let component = result["component"].as_str().expect("component");
    assert!(component.starts_with("cmp_"), "{result}");
    component.to_string()
}

#[test]
fn one_member_becomes_a_definition_with_no_instance() {
    let mut s = Spec::new();
    let a = s.a_box(0.0);
    let result = s.ok_one_undo(CREATE, json!({ "members": [a], "place": false }));
    let component = component_only(&result);
    assert!(s.doc.instance_ids().is_empty());
    assert_eq!(s.doc.component_ids().len(), 1);
    let entity = s.entity(&component);
    assert_eq!(entity["member_objects"], json!([a]), "{entity}");
    assert_eq!(entity["instances"], json!([]), "{entity}");
    let scene = s.ok("hew.query.scene", json!({}));
    assert_eq!(scene["tree"], json!([]), "nothing is left in the world");
}

#[test]
fn several_members_become_one_definition_with_no_instance() {
    let mut s = Spec::new();
    let (a, b, c) = (s.a_box(0.0), s.a_box(2.0), s.a_box(4.0));
    let result = s.ok_one_undo(CREATE, json!({ "members": [a, b], "place": false }));
    let component = component_only(&result);
    assert!(s.doc.instance_ids().is_empty());
    let entity = s.entity(&component);
    assert_eq!(entity["member_objects"].as_array().expect("list").len(), 2);
    let scene = s.ok("hew.query.scene", json!({}));
    let tree = scene["tree"].as_array().expect("tree");
    assert_eq!(tree.len(), 1, "only the third box stays: {scene}");
    assert_eq!(tree[0]["id"], json!(c));
}

#[test]
fn a_single_members_own_tags_stay_on_it() {
    let mut s = Spec::new();
    let a = s.a_box(0.0);
    s.ok(
        "hew.tag.assign",
        json!({ "id": a, "path": ["Parts", "Legs"] }),
    );
    let object = s.object(&a);
    let tags = s.doc.node_tags(NodeId::Object(object)).to_vec();
    assert_eq!(tags.len(), 1);
    let result = s.ok_one_undo(CREATE, json!({ "members": [a], "place": false }));
    component_only(&result);
    assert_eq!(s.doc.node_tags(NodeId::Object(object)), tags.as_slice());
    assert!(s.doc.instance_ids().is_empty());
}

#[test]
fn place_true_and_an_omitted_place_still_answer_an_instance() {
    for params in [json!({}), json!({ "place": true })] {
        let mut s = Spec::new();
        let a = s.a_box(0.0);
        let mut params = params;
        params["members"] = json!([a]);
        let result = s.ok_one_undo(CREATE, params);
        assert!(
            result["instance"]
                .as_str()
                .expect("instance")
                .starts_with("ins_")
        );
        assert_eq!(s.doc.instance_ids().len(), 1);
    }
}

#[test]
fn a_place_that_is_not_a_boolean_is_invalid() {
    let mut s = Spec::new();
    let a = s.a_box(0.0);
    let before = s.doc.save();
    let r = s.call(CREATE, json!({ "members": [a], "place": "no" }));
    let err = r.error.expect("invalid params");
    assert_eq!(err.code, codes::INVALID_PARAMS, "{err:?}");
    assert!(!format!("{err:?}").contains("unknown field"), "{err:?}");
    assert_eq!(s.doc.save(), before);
}

#[test]
fn placing_the_definition_twice_gives_two_copies_and_no_stray_first() {
    let mut s = Spec::new();
    let a = s.a_box(0.0);
    let result = s.ok(CREATE, json!({ "members": [a], "place": false }));
    let component = component_only(&result);
    let first = s.ok_one_undo("hew.component.place", json!({ "component": component }));
    let second = s.ok_one_undo(
        "hew.component.place",
        json!({ "component": component, "pose": { "translation": [3.0, 0.0, 0.0] } }),
    );
    assert_ne!(first["instance"], second["instance"]);
    assert_eq!(s.doc.instance_ids().len(), 2);
    let entity = s.entity(&component);
    assert_eq!(entity["instances"].as_array().expect("list").len(), 2);
    let scene = s.ok("hew.query.scene", json!({}));
    assert_eq!(scene["tree"].as_array().expect("tree").len(), 2, "{scene}");
}

#[test]
fn the_component_chains_into_a_place_in_one_transaction() {
    let mut s = Spec::new();
    let a = s.a_box(0.0);
    let depth = s.doc.undo_depth();
    let r = s.call(
        "hew.doc.transact",
        json!({ "commands": [
            { "method": CREATE, "as": "c", "params": { "members": [a], "place": false } },
            { "method": "hew.component.place", "params": {
                "component": { "$ref": "c#/component" } } }
        ] }),
    );
    assert!(r.error.is_none(), "{:?}", r.error);
    assert_eq!(s.doc.undo_depth(), depth + 1);
    assert_eq!(s.doc.instance_ids().len(), 1);
    s.doc.undo().expect("undo");
    assert!(s.doc.component_ids().is_empty());
    assert!(s.doc.instance_ids().is_empty());
    assert_eq!(s.doc.visible_object_ids().len(), 1);
}

#[test]
fn in_a_group_session_the_member_leaves_and_nothing_folds_back() {
    let mut s = Spec::new();
    let (a, b) = (s.a_box(0.0), s.a_box(2.0));
    s.ok("hew.group.create", json!({ "members": [a, b] }));
    let group = s.doc.group_ids()[0];
    s.doc.open_group_session(group).expect("open");

    let depth = s.doc.undo_depth();
    let result = s.ok(CREATE, json!({ "members": [a], "place": false }));
    component_only(&result);
    assert_eq!(s.doc.undo_depth(), depth + 1, "one undo entry");
    s.doc.close_group_session().expect("close");

    assert!(s.doc.instance_ids().is_empty());
    assert_eq!(s.doc.component_ids().len(), 1);
    let members = s.doc.group_members(group).expect("group");
    assert_eq!(members, vec![NodeId::Object(s.object(&b))]);

    s.doc.undo().expect("undo the close");
    s.doc.undo().expect("undo the create");
    assert!(s.doc.component_ids().is_empty());
}

#[test]
fn all_of_a_groups_children_leave_an_empty_group_behind() {
    let mut s = Spec::new();
    let (a, b) = (s.a_box(0.0), s.a_box(2.0));
    let group = s.ok("hew.group.create", json!({ "members": [a, b] }))["group"]
        .as_str()
        .expect("group")
        .to_string();
    let children = s.entity(&group)["members"].clone();
    assert_eq!(children.as_array().expect("members").len(), 2);
    let result = s.ok_one_undo(CREATE, json!({ "members": [a, b], "place": false }));
    component_only(&result);
    assert!(s.doc.instance_ids().is_empty());
    assert_eq!(
        s.entity(&group)["members"],
        json!([]),
        "the group stays, empty"
    );
    s.doc.undo().expect("undo");
    assert_eq!(s.entity(&group)["members"], children);
}
