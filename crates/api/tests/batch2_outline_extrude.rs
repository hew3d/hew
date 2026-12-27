//! `hew.solid.extrude` given an `outline` in place of a `region`: the
//! result and its face tokens, holes, winding, distance, invalid params,
//! undo, independence from the solids it touches, and both edit sessions.

use api::{Connection, DispatchOutcome, Grant, NoHost, Request, RequestId, Response, codes};
use kernel::{Document, NodeId};
use serde_json::{Value, json};

static REGISTRY: std::sync::LazyLock<api::Registry> =
    std::sync::LazyLock::new(api::Registry::protocol_1);

const EXTRUDE: &str = "hew.solid.extrude";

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

    fn transact(&mut self, commands: Value) -> Vec<Value> {
        let r = self.call("hew.doc.transact", json!({ "commands": commands }));
        assert!(r.error.is_none(), "transact refused: {:?}", r.error);
        r.result.expect("a result")["results"]
            .as_array()
            .expect("results")
            .clone()
    }

    /// A typed refusal that leaves the document untouched.
    fn refused(&mut self, method: &str, params: Value) -> Value {
        let before = self.doc.save();
        let r = self.call(method, params);
        let err = r
            .error
            .unwrap_or_else(|| panic!("{method} was expected to refuse"));
        assert_eq!(err.code, codes::REFUSED, "{err:?}");
        assert_eq!(self.doc.save(), before, "a refusal changes nothing");
        err.data.expect("refusal data")
    }

    /// Invalid params whose text contains `needle`, the document untouched.
    /// An answer that only says the parameter is unknown does not count.
    fn invalid(&mut self, params: Value, needle: &str) {
        let before = self.doc.save();
        let r = self.call(EXTRUDE, params.clone());
        let err = r.error.unwrap_or_else(|| panic!("accepted: {params}"));
        assert_eq!(err.code, codes::INVALID_PARAMS, "{err:?}");
        let text = format!("{err:?}");
        assert!(!text.contains("unknown field"), "{text}");
        assert!(text.contains(needle), "wanted {needle:?} in {text}");
        assert_eq!(self.doc.save(), before, "invalid params change nothing");
    }

    fn measure(&mut self, id: &str) -> Value {
        self.ok("hew.query.measure", json!({ "id": id }))
    }

    /// The entity without the document clock every query answers with.
    fn entity(&mut self, id: &str) -> Value {
        let mut entity = self.ok("hew.query.entity", json!({ "id": id }));
        let map = entity.as_object_mut().expect("an entity");
        map.remove("generation");
        map.remove("epoch");
        entity
    }

    /// A box drawn and extruded from the ground.
    fn a_box(&mut self, min: [f64; 2], max: [f64; 2], height: f64) -> String {
        let results = self.transact(json!([
            { "method": "hew.sketch.draw_rect", "as": "r", "params": {
                "plane": { "ground": true },
                "corner_a": [min[0], min[1], 0.0], "corner_b": [max[0], max[1], 0.0] } },
            { "method": EXTRUDE, "params": {
                "region": { "$ref": "r#/region_id" }, "distance": height } }
        ]));
        results[1]["object_id"].as_str().expect("id").to_string()
    }
}

/// A square loop at height `z`, counterclockwise seen from +Z.
fn square(x0: f64, y0: f64, x1: f64, y1: f64, z: f64) -> Value {
    json!([[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]])
}

fn reversed(loop_points: &Value) -> Value {
    let mut points = loop_points.as_array().expect("a loop").clone();
    points.reverse();
    Value::Array(points)
}

fn outline_on(z: f64, loops: Vec<Value>) -> Value {
    json!({ "plane": { "origin": [0.0, 0.0, z], "normal": [0.0, 0.0, 1.0] }, "loops": loops })
}

fn unit_outline() -> Value {
    outline_on(0.0, vec![square(0.0, 0.0, 1.0, 1.0, 0.0)])
}

fn holed_loops() -> (Value, Value) {
    (
        square(0.0, 0.0, 1.0, 1.0, 0.0),
        square(0.25, 0.25, 0.75, 0.75, 0.0),
    )
}

fn extrude(outline: Value, distance: f64) -> Value {
    json!({ "outline": outline, "distance": distance })
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn assert_volume(measured: &Value, expected: f64) {
    let volume = measured["volume"].as_f64().expect("volume");
    assert!(
        close(volume, expected),
        "volume {volume}, wanted {expected}"
    );
}

fn assert_bbox(measured: &Value, min: [f64; 3], max: [f64; 3]) {
    for (key, wanted) in [("min", min), ("max", max)] {
        for (axis, wanted) in wanted.iter().enumerate() {
            let got = measured["bbox"][key][axis].as_f64().expect("number");
            assert!(close(got, *wanted), "bbox {key}: {measured}");
        }
    }
}

#[test]
fn an_outline_extrudes_into_one_solid_and_answers_only_its_object_id() {
    let mut s = Spec::new();
    let depth = s.doc.undo_depth();
    let result = s.ok(EXTRUDE, extrude(unit_outline(), 2.0));
    let keys: Vec<&String> = result.as_object().expect("object").keys().collect();
    assert_eq!(keys, ["object_id"], "{result}");
    let id = result["object_id"].as_str().expect("id").to_string();
    assert!(id.starts_with("obj_"), "{id}");
    assert_eq!(s.doc.undo_depth(), depth + 1, "one undo entry");
    assert_eq!(s.doc.visible_object_ids().len(), 1);
    assert!(s.doc.sketch_ids().is_empty(), "no sketch is created");
    let entity = s.entity(&id);
    assert_eq!(entity["watertight"], true);
    assert_eq!(entity["face_count"], 6);
    let measured = s.measure(&id);
    assert_volume(&measured, 2.0);
    assert_bbox(&measured, [0.0, 0.0, 0.0], [1.0, 1.0, 2.0]);
}

#[test]
fn an_outline_extrude_undoes_to_an_empty_document_and_redoes() {
    let mut s = Spec::new();
    let before = s.doc.save();
    s.ok(EXTRUDE, extrude(unit_outline(), 1.0));
    s.doc.undo().expect("undo");
    assert_eq!(s.doc.save(), before, "undo is byte-identical");
    assert!(s.doc.visible_object_ids().is_empty());
    assert!(s.doc.sketch_ids().is_empty(), "no sketch is left behind");
    s.doc.redo().expect("redo");
    assert_eq!(s.doc.visible_object_ids().len(), 1);
    assert!(s.doc.sketch_ids().is_empty());
}

/// Pushes one face named by its token and answers the solid's measure.
fn push_token(distance: f64, token: &str) -> Value {
    let mut s = Spec::new();
    let results = s.transact(json!([
        { "method": EXTRUDE, "as": "b", "params": extrude(unit_outline(), distance) },
        { "method": "hew.solid.push_pull", "params": {
            "face": { "$face": format!("b#{token}") }, "distance": 0.5 } }
    ]));
    let id = results[0]["object_id"].as_str().expect("id").to_string();
    s.measure(&id)
}

#[test]
fn top_is_the_cap_facing_the_plane_normal() {
    assert_bbox(&push_token(1.0, "top"), [0.0, 0.0, 0.0], [1.0, 1.0, 1.5]);
}

#[test]
fn base_is_the_cap_facing_against_the_plane_normal() {
    assert_bbox(&push_token(1.0, "base"), [0.0, 0.0, -0.5], [1.0, 1.0, 1.0]);
}

#[test]
fn a_negative_distance_keeps_the_token_names_of_the_plane_normal() {
    assert_bbox(&push_token(-1.0, "top"), [0.0, 0.0, -1.0], [1.0, 1.0, 0.5]);
    assert_bbox(&push_token(-1.0, "base"), [0.0, 0.0, -1.5], [1.0, 1.0, 0.0]);
}

#[test]
fn side_tokens_name_the_walls() {
    for n in 1..=4 {
        assert_volume(&push_token(1.0, &format!("side.{n}")), 1.5);
    }
}

#[test]
fn a_later_loop_is_a_hole_whose_walls_are_sides_too() {
    let mut s = Spec::new();
    let (outer, hole) = holed_loops();
    let holed = extrude(outline_on(0.0, vec![outer, hole]), 1.0);
    let result = s.ok(EXTRUDE, holed.clone());
    let id = result["object_id"].as_str().expect("id").to_string();
    let entity = s.entity(&id);
    assert_eq!(entity["watertight"], true);
    assert_eq!(entity["face_count"], 10);
    assert_volume(&s.measure(&id), 0.75);

    let pushed = s.transact(json!([
        { "method": EXTRUDE, "as": "b", "params": holed },
        { "method": "hew.solid.push_pull", "params": {
            "face": { "$face": "b#side.8" }, "distance": 0.05 } }
    ]));
    assert_eq!(pushed.len(), 2);
    let r = s.call(
        "hew.doc.transact",
        json!({ "commands": [
            { "method": EXTRUDE, "as": "b", "params": {
                "outline": outline_on(0.0, vec![holed_loops().0, holed_loops().1]),
                "distance": 1.0 } },
            { "method": "hew.solid.push_pull", "params": {
                "face": { "$face": "b#side.9" }, "distance": 0.05 } }
        ] }),
    );
    let data = r.error.expect("there are only eight walls").data;
    assert_eq!(data.expect("data")["failed_index"], 1);
}

#[test]
fn loop_winding_does_not_matter() {
    let (outer, hole) = holed_loops();
    for loops in [
        vec![outer.clone(), hole.clone()],
        vec![outer.clone(), reversed(&hole)],
        vec![reversed(&outer), hole.clone()],
        vec![reversed(&outer), reversed(&hole)],
    ] {
        let mut s = Spec::new();
        let results = s.transact(json!([
            { "method": EXTRUDE, "as": "b", "params": extrude(outline_on(0.0, loops.clone()), 1.0) },
            { "method": "hew.solid.push_pull", "params": {
                "face": { "$face": "b#top" }, "distance": 1.0 } }
        ]));
        let id = results[0]["object_id"].as_str().expect("id").to_string();
        assert_eq!(s.entity(&id)["watertight"], true, "{loops:?}");
        let measured = s.measure(&id);
        assert_volume(&measured, 1.5);
        assert_bbox(&measured, [0.0, 0.0, 0.0], [1.0, 1.0, 2.0]);
    }
}

#[test]
fn distance_runs_along_the_plane_normal() {
    let yz = json!([
        [2.0, 0.0, 0.0],
        [2.0, 1.0, 0.0],
        [2.0, 1.0, 1.0],
        [2.0, 0.0, 1.0]
    ]);
    for (normal, distance, min_x, max_x) in [
        ([1.0, 0.0, 0.0], 0.5, 2.0, 2.5),
        ([1.0, 0.0, 0.0], -0.5, 1.5, 2.0),
        ([-1.0, 0.0, 0.0], 0.5, 1.5, 2.0),
    ] {
        let mut s = Spec::new();
        let outline = json!({
            "plane": { "origin": [2.0, 0.0, 0.0], "normal": normal }, "loops": [yz.clone()] });
        let result = s.ok(EXTRUDE, extrude(outline, distance));
        let id = result["object_id"].as_str().expect("id").to_string();
        let measured = s.measure(&id);
        assert_volume(&measured, 0.5);
        assert_bbox(&measured, [min_x, 0.0, 0.0], [max_x, 1.0, 1.0]);
    }
}

#[test]
fn a_distance_too_small_refuses_as_the_region_path_does() {
    for distance in [0.0, 1e-10, -1e-10] {
        let mut s = Spec::new();
        let data = s.refused(EXTRUDE, extrude(unit_outline(), distance));
        assert_eq!(data["refusal"], "distance_too_small", "{distance}: {data}");
    }
}

#[test]
fn both_region_and_outline_is_invalid() {
    let mut s = Spec::new();
    let rect = s.ok(
        "hew.sketch.draw_rect",
        json!({ "plane": { "ground": true }, "corner_a": [5, 5, 0], "corner_b": [6, 6, 0] }),
    );
    s.invalid(
        json!({ "region": rect["region_id"], "outline": unit_outline(), "distance": 1.0 }),
        "outline",
    );
}

#[test]
fn neither_region_nor_outline_is_invalid() {
    let mut s = Spec::new();
    s.invalid(json!({ "distance": 1.0 }), "region");
}

#[test]
fn a_plane_parameter_beside_an_outline_is_invalid() {
    let mut s = Spec::new();
    s.invalid(
        json!({ "plane": { "ground": true }, "outline": unit_outline(), "distance": 1.0 }),
        "plane",
    );
}

#[test]
fn an_outline_with_no_loops_is_invalid() {
    Spec::new().invalid(
        extrude(outline_on(0.0, vec![]), 1.0),
        "at least the outer loop",
    );
}

#[test]
fn a_loop_of_two_points_is_invalid() {
    Spec::new().invalid(
        extrude(outline_on(0.0, vec![json!([[0, 0, 0], [1, 0, 0]])]), 1.0),
        "at least 3 points",
    );
}

#[test]
fn a_repeated_point_is_invalid() {
    let repeated = json!([[0, 0, 0], [1, 0, 0], [1, 0, 0], [0, 1, 0]]);
    Spec::new().invalid(extrude(outline_on(0.0, vec![repeated]), 1.0), "coincide");
}

#[test]
fn a_loop_crossing_itself_is_invalid() {
    let bowtie = json!([[0, 0, 0], [1, 1, 0], [1, 0, 0], [0, 1, 0]]);
    Spec::new().invalid(
        extrude(outline_on(0.0, vec![bowtie]), 1.0),
        "cross or touch",
    );
}

#[test]
fn a_hole_outside_the_outer_loop_is_invalid() {
    let loops = vec![
        square(0.0, 0.0, 1.0, 1.0, 0.0),
        square(2.0, 2.0, 3.0, 3.0, 0.0),
    ];
    Spec::new().invalid(extrude(outline_on(0.0, loops), 1.0), "inside the first");
}

#[test]
fn a_point_off_the_plane_is_invalid() {
    let lifted = json!([[0, 0, 0], [1, 0, 0], [1, 1, 0.001], [0, 1, 0]]);
    Spec::new().invalid(extrude(outline_on(0.0, vec![lifted]), 1.0), "off the plane");
}

#[test]
fn points_within_the_making_tolerance_of_the_plane_are_on_it() {
    let mut s = Spec::new();
    let near = json!([
        [0, 0, 0.000008],
        [1, 0, -0.000008],
        [1, 1, 0.000008],
        [0, 1, 0]
    ]);
    let result = s.ok(EXTRUDE, extrude(outline_on(0.0, vec![near]), 1.0));
    let id = result["object_id"].as_str().expect("id").to_string();
    assert_eq!(s.entity(&id)["watertight"], true);
    let volume = s.measure(&id)["volume"].as_f64().expect("volume");
    assert!((volume - 1.0).abs() < 1e-4, "{volume}");
}

#[test]
fn an_outline_sharing_an_edge_with_a_solid_stays_a_separate_object() {
    let mut s = Spec::new();
    let a = s.a_box([0.0, 0.0], [1.0, 1.0], 1.0);
    let before = s.entity(&a);
    let outline = outline_on(0.0, vec![square(1.0, 0.0, 2.0, 1.0, 0.0)]);
    let result = s.ok(EXTRUDE, extrude(outline, 1.0));
    let b = result["object_id"].as_str().expect("id").to_string();
    assert_ne!(a, b);
    assert_eq!(s.doc.visible_object_ids().len(), 2);
    assert_eq!(s.entity(&a), before, "the box is untouched");
    assert_volume(&s.measure(&b), 1.0);
}

#[test]
fn an_outline_on_a_solids_face_never_pushes_or_pulls_it() {
    for distance in [0.5, -0.5] {
        let mut s = Spec::new();
        let a = s.a_box([0.0, 0.0], [1.0, 1.0], 1.0);
        let before = s.entity(&a);
        let outline = outline_on(1.0, vec![square(0.25, 0.25, 0.75, 0.75, 1.0)]);
        let result = s.ok(EXTRUDE, extrude(outline, distance));
        let b = result["object_id"].as_str().expect("id").to_string();
        assert_ne!(a, b);
        assert_eq!(s.doc.visible_object_ids().len(), 2);
        assert_eq!(s.entity(&a), before, "the box is untouched");
        assert_volume(&s.measure(&a), 1.0);
        assert_volume(&s.measure(&b), 0.125);
    }
}

#[test]
fn in_a_group_session_the_solid_folds_into_the_group_at_close() {
    let mut s = Spec::new();
    let a = s.a_box([0.0, 0.0], [1.0, 1.0], 1.0);
    let b = s.a_box([2.0, 0.0], [3.0, 1.0], 1.0);
    let made = s.ok("hew.group.create", json!({ "members": [a, b] }));
    let group_public = made["group"].as_str().expect("group id").to_string();
    let group = s.doc.group_ids()[0];
    s.doc.open_group_session(group).expect("open");

    let depth = s.doc.undo_depth();
    let outline = outline_on(0.0, vec![square(4.0, 0.0, 5.0, 1.0, 0.0)]);
    let result = s.ok(EXTRUDE, extrude(outline, 1.0));
    let new = result["object_id"].as_str().expect("id").to_string();
    assert_eq!(s.doc.undo_depth(), depth + 1, "one undo entry");
    s.doc.close_group_session().expect("close");

    assert!(s.doc.sketch_ids().is_empty());
    assert_eq!(s.doc.group_members(group).expect("group").len(), 3);
    let members = s.entity(&group_public)["members"].to_string();
    assert!(members.contains(&new), "{members}");

    s.doc.undo().expect("undo the close");
    s.doc.undo().expect("undo the extrude");
    assert_eq!(s.doc.visible_object_ids().len(), 2);
}

#[test]
fn in_a_component_session_the_solid_folds_into_the_definition_at_close() {
    let mut s = Spec::new();
    let a = s.a_box([0.0, 0.0], [1.0, 1.0], 1.0);
    s.ok("hew.component.create", json!({ "members": [a] }));
    let instance = s.doc.instance_ids()[0];
    let component = s.doc.component_ids()[0];
    s.doc.open_explode_session(instance).expect("open");

    let depth = s.doc.undo_depth();
    let outline = outline_on(0.0, vec![square(2.0, 0.0, 3.0, 1.0, 0.0)]);
    s.ok(EXTRUDE, extrude(outline, 1.0));
    assert_eq!(s.doc.undo_depth(), depth + 1, "one undo entry");
    s.doc.close_explode_session().expect("close");

    let members = s.doc.def_member_nodes(component).expect("definition");
    assert_eq!(members.len(), 2, "{members:?}");
    assert!(members.iter().all(|m| matches!(m, NodeId::Object(_))));
    assert!(s.doc.sketch_ids().is_empty());

    s.doc.undo().expect("undo the close");
    s.doc.undo().expect("undo the extrude");
    assert_eq!(
        s.doc.def_member_nodes(component).expect("definition").len(),
        1
    );
}
