//! `name`, `material` and `tags` on the reshaping forms whose result names
//! its nodes differently, and the values the fields refuse.

use api::{Connection, DispatchOutcome, Grant, NoHost, Request, RequestId, Response, codes};
use kernel::{Document, EntityRef, Plane, Point3, SketchId};
use serde_json::{Value, json};

static REGISTRY: std::sync::LazyLock<api::Registry> =
    std::sync::LazyLock::new(api::Registry::protocol_1);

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

    fn ok(&mut self, method: &str, params: Value) -> Value {
        let r = self.call(method, params);
        assert!(r.error.is_none(), "{method} refused: {:?}", r.error);
        let v = r.result.expect("a result");
        match v.get("results") {
            Some(results) => results[0].clone(),
            None => v,
        }
    }

    fn material(&mut self) -> Value {
        self.ok(
            "hew.material.create",
            json!({ "name": "Oak", "color": [160, 120, 80] }),
        )["material"]
            .clone()
    }

    fn a_box(&mut self) -> Value {
        self.ok(
            "hew.solid.extrude",
            json!({ "distance": 1.0, "outline": {
                "plane": { "origin": [0, 0, 0], "normal": [0, 0, 1] },
                "loops": [[[0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 1, 0]]] } }),
        )["object_id"]
            .clone()
    }

    fn entity(&mut self, id: &Value) -> Value {
        self.ok("hew.query.entity", json!({ "id": id }))
    }
}

#[test]
fn a_through_cut_dresses_every_piece_it_names() {
    let mut s = Spec::new();
    let material = s.material();
    let a = s.a_box();
    // A slot across the top face, pushed past the bottom, severs the box.
    let face = json!({ "object": a, "at": [0.1, 0.1, 1.0] });
    s.ok(
        "hew.sketch.draw_rect",
        json!({ "plane": { "face": face },
                "corner_a": [0.4, 0.0, 1.0], "corner_b": [0.6, 1.0, 1.0] }),
    );
    let got = s.ok(
        "hew.solid.push_pull",
        json!({ "face": { "object": a, "at": [0.5, 0.5, 1.0] }, "distance": -2.0,
                "name": "Half", "material": material, "tags": [["Cut"]] }),
    );
    let pieces = got["object_ids"].as_array().expect("pieces").clone();
    assert_eq!(pieces.len(), 2, "{got}");
    for piece in &pieces {
        let e = s.entity(piece);
        assert_eq!(e["name"], "Half", "{e}");
        assert_eq!(e["tags"], json!([["Cut"]]), "{e}");
    }
}

#[test]
fn a_push_on_a_definition_member_dresses_that_member() {
    let mut s = Spec::new();
    let material = s.material();
    let a = s.a_box();
    let made = s.ok("hew.component.create", json!({ "members": [a] }));
    let instance = made["instance"].clone();
    let got = s.ok(
        "hew.solid.push_pull",
        json!({ "face": { "path": [instance, a], "at": [0.5, 0.5, 1.0] }, "distance": 0.5,
                "name": "Member", "material": material, "tags": [["Inner"]] }),
    );
    let e = s.entity(&got["object_id"]);
    assert_eq!(e["name"], "Member", "{e}");
    assert_eq!(e["tags"], json!([["Inner"]]), "{e}");
}

#[test]
fn a_null_material_unpaints_the_reshaped_object() {
    let mut s = Spec::new();
    let material = s.material();
    let a = s.a_box();
    let unpainted = s.entity(&a);
    s.ok(
        "hew.material.paint",
        json!({ "id": a, "material": material }),
    );
    s.ok(
        "hew.solid.push_pull",
        json!({ "face": { "object": a, "at": [0.5, 0.5, 1.0] }, "distance": 0.5,
                "material": null }),
    );
    assert_eq!(s.entity(&a)["material"], unpainted["material"]);
}

#[test]
fn a_later_command_names_what_an_earlier_one_was_given() {
    let mut s = Spec::new();
    let r = s.call(
        "hew.doc.transact",
        json!({ "commands": [
            { "method": "hew.material.create", "as": "m",
              "params": { "name": "Oak", "color": [1, 2, 3] } },
            { "method": "hew.solid.extrude",
              "params": { "distance": 1.0, "material": { "$ref": "m#/material" },
                "outline": { "plane": { "origin": [0, 0, 0], "normal": [0, 0, 1] },
                  "loops": [[[0, 0, 0], [1, 0, 0], [1, 1, 0]]] } } }
        ] }),
    );
    assert!(r.error.is_none(), "{:?}", r.error);
}

#[test]
fn a_field_of_the_wrong_shape_is_invalid_and_creates_nothing() {
    let mut s = Spec::new();
    let before = s.doc.save();
    for (field, value) in [
        ("name", json!(null)),
        ("name", json!(3)),
        ("material", json!(3)),
        ("tags", json!(null)),
        ("tags", json!("Roof")),
        ("tags", json!([[""]])),
    ] {
        let mut params = json!({ "distance": 1.0, "outline": {
            "plane": { "origin": [0, 0, 0], "normal": [0, 0, 1] },
            "loops": [[[0, 0, 0], [1, 0, 0], [1, 1, 0]]] } });
        params[field] = value.clone();
        let err = s
            .call("hew.solid.extrude", params)
            .error
            .unwrap_or_else(|| panic!("{field}: {value} accepted"));
        assert_eq!(err.code, codes::INVALID_PARAMS, "{field}: {value}: {err:?}");
        assert!(s.doc.save() == before, "{field}: {value}");
    }
}

/// The floor and four of the other faces of the unit cube moved `x0` along X,
/// as raw faces, leaving the face at `open_x` (0 or 1) out. With `lid`, the
/// top is left out instead.
fn raw_faces(s: &mut Spec, x0: f64, open: usize) -> Vec<String> {
    let p = |x: f64, y: f64, z: f64| Point3::new(x0 + x, y, z);
    let faces = [
        // bottom, top, front, back, x = 0, x = 1
        [p(0., 0., 0.), p(1., 0., 0.), p(1., 1., 0.), p(0., 1., 0.)],
        [p(0., 0., 1.), p(1., 0., 1.), p(1., 1., 1.), p(0., 1., 1.)],
        [p(0., 0., 0.), p(1., 0., 0.), p(1., 0., 1.), p(0., 0., 1.)],
        [p(0., 1., 0.), p(1., 1., 0.), p(1., 1., 1.), p(0., 1., 1.)],
        [p(0., 0., 0.), p(0., 1., 0.), p(0., 1., 1.), p(0., 0., 1.)],
        [p(1., 0., 0.), p(1., 1., 0.), p(1., 1., 1.), p(1., 0., 1.)],
    ];
    let mut ids = Vec::new();
    for (i, corners) in faces.iter().enumerate() {
        if i == open {
            continue;
        }
        let sketch: SketchId = s
            .doc
            .add_sketch(Plane::from_polygon(corners).expect("planar"));
        s.doc.begin_sketch_gesture(sketch).expect("gesture");
        let sk = s.doc.sketch_mut(sketch).expect("live");
        for i in 0..4 {
            sk.add_segment(corners[i], corners[(i + 1) % 4])
                .expect("segment");
        }
        s.doc.end_sketch_gesture(sketch).expect("end");
        let entity = EntityRef::Sketch(sketch);
        ids.push(api::ids::public_id(
            &entity,
            s.doc.sid_of(&entity).expect("sid"),
        ));
    }
    ids
}

/// The names and tags of every solid in the document.
fn assert_all_dressed(s: &mut Spec, material: &Value, count: usize) {
    let objects = s.doc.visible_object_ids();
    assert_eq!(objects.len(), count);
    for object in objects {
        assert_eq!(s.doc.object_name(object), Some("Cell"));
        let painted = s.doc.object(object).expect("live").default_material();
        let painted = painted.map(|m| {
            let entity = EntityRef::Material(m);
            json!(api::ids::public_id(
                &entity,
                s.doc.sid_of(&entity).expect("sid")
            ))
        });
        assert_eq!(painted.as_ref(), Some(material));
        let tags = s.doc.node_tags(kernel::NodeId::Object(object));
        assert_eq!(tags, [vec!["Cells".to_string()]]);
    }
}

fn make_dressed(s: &mut Spec, sketches: Vec<String>, material: &Value) -> Value {
    let before = s.doc.save();
    let depth = s.doc.undo_depth();
    let params = json!({ "sketches": sketches, "name": "Cell", "material": material,
                         "tags": [["Cells"]] });
    s.ok("hew.tag.create", json!({ "path": ["Cells"] }));
    let registered = s.doc.save();
    let got = s.ok("hew.solid.from_faces", params);
    assert!(got["object_id"].is_string(), "{got}");
    assert_eq!(got.as_object().expect("object").len(), 2, "{got}");
    assert_eq!(s.doc.undo_depth(), depth + 1, "one undo entry");
    s.doc.undo().expect("undo");
    assert!(s.doc.save() == registered, "one undo removes all");
    assert!(before != registered);
    s.doc.redo().expect("redo");
    got
}

#[test]
fn from_faces_dresses_every_solid_it_makes() {
    let mut s = Spec::new();
    let material = s.material();
    // Two boxes apart, each with its lid left open for the command to fill.
    let mut sketches = raw_faces(&mut s, 0.0, 1);
    sketches.extend(raw_faces(&mut s, 3.0, 1));
    make_dressed(&mut s, sketches, &material);
    assert_all_dressed(&mut s, &material, 2);
}

/// Two sets of faces that both close against one solid: it grows twice, and
/// the Object in between is gone by the end.
#[test]
fn from_faces_dresses_a_solid_two_cells_grew() {
    let mut s = Spec::new();
    let material = s.material();
    s.a_box();
    // The sides facing the box are left to it.
    let mut sketches = raw_faces(&mut s, 1.0, 4);
    sketches.extend(raw_faces(&mut s, -1.0, 5));
    let got = make_dressed(&mut s, sketches, &material);
    // The result names the solid left standing, not one it grew through.
    assert_eq!(s.entity(&got["object_id"])["name"], "Cell");
    assert_all_dressed(&mut s, &material, 1);
}

/// A definition's own drawing has no place to extrude a world Object into.
#[test]
fn extrude_answers_unknown_sketch_for_a_definitions_drawing() {
    let mut s = Spec::new();
    let a = s.a_box();
    let rect = s.ok(
        "hew.sketch.draw_rect",
        json!({ "plane": { "origin": [0, 0, 1], "normal": [0, 0, 1] },
                "corner_a": [3.0, 0.0, 1.0], "corner_b": [4.0, 1.0, 1.0] }),
    );
    let resolver = api::IdResolver::new(&s.doc);
    let Some(EntityRef::Object(object)) = resolver.resolve(a.as_str().expect("id")) else {
        panic!("{a} is no object");
    };
    let (sketch, _) = resolver
        .resolve_region(rect["region_id"].as_str().expect("region"))
        .expect("region");
    s.doc
        .set_sketch_object_owner(sketch, Some(object))
        .expect("owner");
    s.ok("hew.component.create", json!({ "members": [a] }));
    let err = s
        .call(
            "hew.solid.extrude",
            json!({ "region": rect["region_id"], "distance": 1.0 }),
        )
        .error
        .expect("refused");
    assert_eq!(err.data.expect("data")["refusal"], "unknown_sketch");
}
