//! `name`, `material` and `tags` on the ten commands that make (or reshape)
//! a solid: the result is what `hew.entity.rename`, `hew.material.paint` and
//! `hew.tag.assign` leave when called next, in the creation's own undo step.
//!
//! Loft and revolve are preview features, so their tests are compiled into a
//! preview build only (`HEW_PREVIEW=1`).
#![cfg_attr(not(hew_preview), allow(dead_code))]

use api::{Connection, DispatchOutcome, Grant, NoHost, Request, RequestId, Response, codes};
use kernel::{Document, EntityRef, NodeId, Plane, Point3, SketchId};
use serde_json::{Value, json};

static REGISTRY: std::sync::LazyLock<api::Registry> =
    std::sync::LazyLock::new(api::Registry::protocol_1);

const NAME: &str = "Rafter";

fn tag_paths() -> Vec<Vec<&'static str>> {
    vec![vec!["Structure", "Roof"], vec!["Phase 1"]]
}

struct Spec {
    conn: Connection,
    doc: Document,
    next: i64,
}

/// Drops the document clock, which differs between two documents that took
/// a different number of edits to reach the same state.
fn without_clock(mut v: Value) -> Value {
    match &mut v {
        Value::Object(map) => {
            map.remove("generation");
            map.remove("epoch");
            for (_, child) in map.iter_mut() {
                *child = without_clock(child.take());
            }
        }
        Value::Array(list) => {
            for child in list.iter_mut() {
                *child = without_clock(child.take());
            }
        }
        _ => {}
    }
    v
}

impl Spec {
    fn on(doc: Document) -> Spec {
        let mut s = Spec {
            conn: Connection::new(Grant::core(), "test").with_strict_refusals(),
            doc,
            next: 0,
        };
        s.ok("hew.meta.hello", json!({ "protocol": 1 }));
        s.ok("hew.doc.attach", json!({}));
        s
    }

    fn new() -> Spec {
        Spec::on(Document::new())
    }

    /// The same document, on its own connection.
    fn fork(&self) -> Spec {
        Spec::on(self.doc.clone())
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
        let v = match v.get("results") {
            Some(results) => results[0].clone(),
            None => v,
        };
        without_clock(v)
    }

    fn material(&mut self) -> String {
        self.ok(
            "hew.material.create",
            json!({ "name": "Oak", "color": [160, 120, 80] }),
        )["material"]
            .as_str()
            .expect("material")
            .to_string()
    }

    /// A box from `min` to `max`, extruded from an outline.
    fn a_box(&mut self, min: [f64; 3], max: [f64; 3]) -> String {
        let z = min[2];
        self.ok(
            "hew.solid.extrude",
            json!({ "distance": max[2] - min[2], "outline": {
                "plane": { "origin": [0.0, 0.0, z], "normal": [0.0, 0.0, 1.0] },
                "loops": [[[min[0], min[1], z], [max[0], min[1], z],
                           [max[0], max[1], z], [min[0], max[1], z]]]
            } }),
        )["object_id"]
            .as_str()
            .expect("id")
            .to_string()
    }

    fn rect_region(&mut self, z: f64, half: f64) -> String {
        self.ok(
            "hew.sketch.draw_rect",
            json!({ "plane": { "origin": [0, 0, z], "normal": [0, 0, 1] },
                    "corner_a": [-half, -half, z], "corner_b": [half, half, z] }),
        )["region_id"]
            .as_str()
            .expect("region")
            .to_string()
    }

    fn node(&self, public: &str) -> NodeId {
        match api::IdResolver::new(&self.doc).resolve(public) {
            Some(EntityRef::Object(o)) => NodeId::Object(o),
            Some(EntityRef::Group(g)) => NodeId::Group(g),
            other => panic!("{public} is no object or group: {other:?}"),
        }
    }

    fn public(&self, entity: EntityRef) -> String {
        api::ids::public_id(&entity, self.doc.sid_of(&entity).expect("a stable id"))
    }

    /// The Objects a result node stands for: itself, or a group's members.
    fn objects_of(&self, public: &str) -> Vec<String> {
        match self.node(public) {
            NodeId::Group(g) => self
                .doc
                .group_members(g)
                .expect("a group")
                .into_iter()
                .map(|m| match m {
                    NodeId::Object(o) => self.public(EntityRef::Object(o)),
                    other => panic!("a piece that is no object: {other:?}"),
                })
                .collect(),
            _ => vec![public.to_string()],
        }
    }

    fn listed_tags(&mut self) -> Vec<Value> {
        self.ok("hew.query.scene", json!({}))["tags"]
            .as_array()
            .expect("tags")
            .iter()
            .map(|t| t["path"].clone())
            .collect()
    }
}

/// A document ready for one creating command.
struct Scenario {
    spec: Spec,
    method: &'static str,
    params: Value,
    /// The Object the command reshapes, when its result may not name it.
    reshaped: Option<String>,
}

fn scenario(spec: Spec, method: &'static str, params: Value) -> Scenario {
    Scenario {
        spec,
        method,
        params,
        reshaped: None,
    }
}

/// Every node the result names.
fn result_nodes(result: &Value, reshaped: Option<&str>) -> Vec<String> {
    let mut nodes = Vec::new();
    for key in ["object_id", "object_ids", "result", "positive", "negative"] {
        match result.get(key) {
            Some(Value::String(s)) => nodes.push(s.clone()),
            Some(Value::Array(list)) => {
                nodes.extend(list.iter().map(|v| v.as_str().expect("id").to_string()))
            }
            _ => {}
        }
    }
    if nodes.is_empty() {
        nodes.extend(reshaped.map(str::to_string));
    }
    assert!(!nodes.is_empty(), "the result names no node: {result}");
    nodes
}

fn with_fields(params: &Value, material: &str) -> Value {
    let mut p = params.clone();
    p["name"] = json!(NAME);
    p["material"] = json!(material);
    p["tags"] = json!(tag_paths());
    p
}

/// One undo step: `depth` grows by one and undo gives back the same bytes.
/// The tags are registered first, since registration takes no undo entry.
fn assert_one_undo(base: &Spec, method: &str, params: Value) {
    let mut s = base.fork();
    for path in tag_paths() {
        s.ok("hew.tag.create", json!({ "path": path }));
    }
    let before = s.doc.save();
    let depth = s.doc.undo_depth();
    s.ok(method, params);
    assert_eq!(s.doc.undo_depth(), depth + 1, "{method}: one undo entry");
    s.doc.undo().expect("undo");
    assert!(s.doc.save() == before, "{method}: undo restores the bytes");
}

/// The creation with the three fields against the creation followed by the
/// three commands.
fn check(build: fn() -> Scenario) {
    let Scenario {
        mut spec,
        method,
        params,
        reshaped,
    } = build();
    let material = spec.material();
    // The command itself, without the new fields, is one undo step.
    assert_one_undo(&spec, method, params.clone());

    let mut together = spec.fork();
    let got = together.ok(method, with_fields(&params, &material));

    let mut apart = spec.fork();
    let expected = apart.ok(method, params.clone());
    assert_eq!(got, expected, "{method}: the fields change no result");
    let nodes = result_nodes(&expected, reshaped.as_deref());
    for node in &nodes {
        apart.ok("hew.entity.rename", json!({ "id": node, "name": NAME }));
        for object in apart.objects_of(node) {
            apart.ok(
                "hew.material.paint",
                json!({ "id": object, "material": material }),
            );
        }
        for path in tag_paths() {
            apart.ok("hew.tag.assign", json!({ "id": node, "path": path }));
        }
    }

    for node in &nodes {
        let id = together.node(node);
        let name = match id {
            NodeId::Object(o) => together.doc.object_name(o),
            NodeId::Group(g) => together.doc.group_name(g),
            NodeId::Instance(i) => together.doc.instance_name(i),
        };
        assert_eq!(name, Some(NAME), "{method}: name of {node}");
        let mut tags = together.doc.node_tags(id).to_vec();
        tags.sort();
        let mut wanted: Vec<Vec<String>> = tag_paths()
            .iter()
            .map(|p| p.iter().map(|s| s.to_string()).collect())
            .collect();
        wanted.sort();
        assert_eq!(tags, wanted, "{method}: tags of {node}");
        for object in together.objects_of(node) {
            let NodeId::Object(o) = together.node(&object) else {
                panic!("{object} is no object");
            };
            let painted = together
                .doc
                .object(o)
                .expect("live")
                .default_material()
                .map(|m| together.public(EntityRef::Material(m)));
            assert_eq!(painted.as_ref(), Some(&material), "{method}: {object}");
            assert_eq!(
                together.ok("hew.query.faces", json!({ "object": object })),
                apart.ok("hew.query.faces", json!({ "object": object })),
                "{method}: faces of {object}"
            );
            assert_eq!(
                together.ok("hew.query.entity", json!({ "id": object })),
                apart.ok("hew.query.entity", json!({ "id": object })),
                "{method}: {object}"
            );
        }
        assert_eq!(
            together.ok("hew.query.entity", json!({ "id": node })),
            apart.ok("hew.query.entity", json!({ "id": node })),
            "{method}: {node}"
        );
    }
    assert_eq!(
        together.ok("hew.query.scene", json!({})),
        apart.ok("hew.query.scene", json!({})),
        "{method}: the scene"
    );

    assert_one_undo(&spec, method, with_fields(&params, &material));

    let listed = together.listed_tags();
    for path in tag_paths() {
        assert!(listed.contains(&json!(path)), "{method}: {path:?} listed");
        together.ok("hew.tag.delete", json!({ "path": path }));
    }
    assert!(together.listed_tags().is_empty(), "{method}: deleted");
}

/// An unknown material refuses `unknown_material` and nothing is created.
fn check_unknown_material(build: fn() -> Scenario) {
    let Scenario {
        mut spec,
        method,
        params,
        ..
    } = build();
    let before = spec.doc.save();
    let depth = spec.doc.undo_depth();
    let r = spec.call(method, with_fields(&params, "mat_ffffffffffff"));
    let err = r
        .error
        .unwrap_or_else(|| panic!("{method} accepted an unknown material"));
    assert_eq!(err.code, codes::REFUSED, "{method}: {err:?}");
    assert_eq!(
        err.data.expect("data")["refusal"],
        "unknown_material",
        "{method}"
    );
    assert!(spec.doc.save() == before, "{method}: nothing is created");
    assert_eq!(spec.doc.undo_depth(), depth, "{method}");
}

// ------------------------------------------------------------- scenarios

fn extrude_region() -> Scenario {
    let mut s = Spec::new();
    let region = s.rect_region(0.0, 0.5);
    scenario(
        s,
        "hew.solid.extrude",
        json!({ "region": region, "distance": 1.0 }),
    )
}

fn extrude_outline() -> Scenario {
    scenario(
        Spec::new(),
        "hew.solid.extrude",
        json!({ "distance": 1.0, "outline": {
            "plane": { "origin": [0, 0, 0], "normal": [0, 0, 1] },
            "loops": [[[0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 1, 0]]] } }),
    )
}

/// A rectangle drawn on a box's top face, extruded by its plane region key:
/// the box is reshaped.
fn extrude_region_over_a_face() -> Scenario {
    let mut s = Spec::new();
    let a = s.a_box([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
    let face = json!({ "object": a, "at": [0.02, 0.02, 1.0] });
    s.ok(
        "hew.sketch.draw_rect",
        json!({ "plane": { "face": face },
                "corner_a": [0.25, 0.25, 1.0], "corner_b": [0.75, 0.75, 1.0] }),
    );
    let plane = json!({ "face": face });
    let units = s.ok("hew.sketch.units", json!({ "plane": plane }));
    let region = units["regions"]
        .as_array()
        .expect("regions")
        .iter()
        .find(|r| {
            r["outer"].as_array().is_some_and(|o| {
                o.iter().all(|p| {
                    let x = p[0].as_f64().unwrap_or(0.0);
                    x > 0.1 && x < 0.9
                })
            })
        })
        .unwrap_or_else(|| panic!("the drawn square: {units}"))["key"]
        .clone();
    let mut sc = scenario(
        s,
        "hew.solid.extrude",
        json!({ "plane": plane, "region": region, "distance": 0.25 }),
    );
    sc.reshaped = Some(a);
    sc
}

fn push_pull() -> Scenario {
    let mut s = Spec::new();
    let a = s.a_box([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
    let mut sc = scenario(
        s,
        "hew.solid.push_pull",
        json!({ "face": { "object": a, "at": [0.5, 0.5, 1.0] }, "distance": 0.5 }),
    );
    sc.reshaped = Some(a);
    sc
}

fn revolve() -> Scenario {
    let mut s = Spec::new();
    let region = s.ok(
        "hew.sketch.draw_line",
        json!({ "plane": { "origin": [0, 0, 0], "normal": [0, -1, 0] },
                "points": [[0, 0, 0], [0.5, 0, 0], [0.5, 0, 1], [0, 0, 1], [0, 0, 0]] }),
    )["region_id"]
        .clone();
    scenario(
        s,
        "hew.solid.revolve",
        json!({ "profile": region, "axis": { "from": [0, 0, 0], "to": [0, 0, 1] } }),
    )
}

fn loft() -> Scenario {
    let mut s = Spec::new();
    let a = s.rect_region(0.0, 0.5);
    let b = s.rect_region(1.0, 0.3);
    scenario(s, "hew.solid.loft", json!({ "profiles": [a, b] }))
}

fn follow_me() -> Scenario {
    let mut s = Spec::new();
    let curve = s.ok(
        "hew.sketch.draw_circle",
        json!({ "plane": { "ground": true }, "center": [0, 0, 0], "radius": 0.1 }),
    )["curve_id"]
        .clone();
    let region = s.ok(
        "hew.sketch.draw_rect",
        json!({ "plane": { "origin": [0.1, 0.0, 0.0], "normal": [0.0, 1.0, 0.0] },
                "corner_a": [0.08, 0.0, -0.02], "corner_b": [0.12, 0.0, 0.02] }),
    )["region_id"]
        .clone();
    scenario(
        s,
        "hew.solid.follow_me",
        json!({ "profile": region, "path": { "curve": curve } }),
    )
}

/// The floor and four walls of a cube as raw faces; `from_faces` fills the
/// lid and makes the solid.
fn from_faces() -> Scenario {
    fn raw_face(doc: &mut Document, c: &[[f64; 3]]) -> SketchId {
        let pts: Vec<Point3> = c.iter().map(|p| Point3::new(p[0], p[1], p[2])).collect();
        let s = doc.add_sketch(Plane::from_polygon(&pts).expect("planar"));
        doc.begin_sketch_gesture(s).expect("gesture");
        let sk = doc.sketch_mut(s).expect("live");
        for i in 0..pts.len() {
            sk.add_segment(pts[i], pts[(i + 1) % pts.len()])
                .expect("segment");
        }
        doc.end_sketch_gesture(s).expect("end");
        s
    }
    let mut s = Spec::new();
    let (a, b, c, d) = ([0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]);
    let (e, f, g, h) = ([0., 0., 1.], [1., 0., 1.], [1., 1., 1.], [0., 1., 1.]);
    let sketches: Vec<SketchId> = [
        [a, b, c, d],
        [a, b, f, e],
        [b, c, g, f],
        [c, d, h, g],
        [d, a, e, h],
    ]
    .iter()
    .map(|face| raw_face(&mut s.doc, face))
    .collect();
    let ids: Vec<String> = sketches
        .into_iter()
        .map(|k| s.public(EntityRef::Sketch(k)))
        .collect();
    scenario(s, "hew.solid.from_faces", json!({ "sketches": ids }))
}

fn boolean(method: &'static str) -> Scenario {
    let mut s = Spec::new();
    let a = s.a_box([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
    let b = s.a_box([0.5, 0.25, 0.25], [1.5, 0.75, 1.25]);
    scenario(s, method, json!({ "a": a, "b": b }))
}

fn union() -> Scenario {
    boolean("hew.solid.union")
}

fn subtract() -> Scenario {
    boolean("hew.solid.subtract")
}

fn intersect() -> Scenario {
    boolean("hew.solid.intersect")
}

/// A bar cut through the middle: a group of two pieces.
fn subtract_into_two_pieces() -> Scenario {
    let mut s = Spec::new();
    let bar = s.a_box([0.0, 0.0, 0.0], [3.0, 1.0, 1.0]);
    let cutter = s.a_box([1.0, -0.5, -0.5], [2.0, 1.5, 1.5]);
    scenario(s, "hew.solid.subtract", json!({ "a": bar, "b": cutter }))
}

fn slice() -> Scenario {
    let mut s = Spec::new();
    let a = s.a_box([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
    scenario(
        s,
        "hew.solid.slice",
        json!({ "object": a, "plane": { "origin": [0, 0, 0.5], "normal": [0, 0, 1] } }),
    )
}

// ----------------------------------------------------------------- tests

#[test]
fn extrude_takes_name_material_and_tags() {
    check(extrude_region);
    check_unknown_material(extrude_region);
}

#[test]
fn an_outline_extrude_takes_name_material_and_tags() {
    check(extrude_outline);
    check_unknown_material(extrude_outline);
}

#[test]
fn a_region_over_a_face_applies_them_to_the_reshaped_object() {
    check(extrude_region_over_a_face);
}

#[test]
fn push_pull_applies_them_to_the_reshaped_object() {
    check(push_pull);
    check_unknown_material(push_pull);
}

#[test]
#[cfg(hew_preview)]
fn revolve_takes_name_material_and_tags() {
    check(revolve);
    check_unknown_material(revolve);
}

#[test]
#[cfg(hew_preview)]
fn loft_takes_name_material_and_tags() {
    check(loft);
    check_unknown_material(loft);
}

#[test]
fn follow_me_takes_name_material_and_tags() {
    check(follow_me);
    check_unknown_material(follow_me);
}

#[test]
fn from_faces_takes_name_material_and_tags() {
    check(from_faces);
    check_unknown_material(from_faces);
}

#[test]
fn union_takes_name_material_and_tags() {
    check(union);
    check_unknown_material(union);
}

#[test]
fn subtract_takes_name_material_and_tags() {
    check(subtract);
    check_unknown_material(subtract);
}

#[test]
fn intersect_takes_name_material_and_tags() {
    check(intersect);
    check_unknown_material(intersect);
}

#[test]
fn a_boolean_in_two_pieces_names_the_group_and_paints_each_piece() {
    let mut s = subtract_into_two_pieces();
    let result = s.spec.fork().ok(s.method, s.params.clone());
    assert_eq!(result["pieces"], 2, "{result}");
    check(subtract_into_two_pieces);
    check_unknown_material(subtract_into_two_pieces);
    // The group is what is named; its pieces keep their own names.
    let material = s.spec.material();
    let group = s.spec.ok(s.method, with_fields(&s.params, &material))["result"]
        .as_str()
        .expect("result")
        .to_string();
    for piece in s.spec.objects_of(&group) {
        let NodeId::Object(o) = s.spec.node(&piece) else {
            panic!("{piece} is no object");
        };
        assert_ne!(s.spec.doc.object_name(o), Some(NAME), "{piece}");
    }
}

#[test]
fn slice_applies_them_to_both_pieces() {
    check(slice);
    check_unknown_material(slice);
}

#[test]
fn an_empty_tag_path_is_invalid_and_creates_nothing() {
    let Scenario {
        mut spec,
        method,
        mut params,
        ..
    } = extrude_outline();
    let before = spec.doc.save();
    params["tags"] = json!([["Structure"], []]);
    let r = spec.call(method, params);
    let err = r.error.expect("invalid");
    assert_eq!(err.code, codes::INVALID_PARAMS, "{err:?}");
    assert!(!format!("{err:?}").contains("unknown field"), "{err:?}");
    assert!(spec.doc.save() == before, "nothing is created");
}
