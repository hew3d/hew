//! `expect: "one_region"` on the five draw commands: a draw whose result
//! would not list exactly one region refuses `unexpected_region_count` and
//! leaves the document as it was.

use api::{Connection, DispatchOutcome, Grant, NoHost, Request, RequestId, Response, codes};
use kernel::{Document, EntityRef, Plane, Point3};
use serde_json::{Value, json};
use std::f64::consts::PI;

static REGISTRY: std::sync::LazyLock<api::Registry> =
    std::sync::LazyLock::new(api::Registry::protocol_1);

const LINE: &str = "hew.sketch.draw_line";
const RECT: &str = "hew.sketch.draw_rect";
const CIRCLE: &str = "hew.sketch.draw_circle";
const POLYGON: &str = "hew.sketch.draw_polygon";
const ARC: &str = "hew.sketch.draw_arc";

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

    /// The `unexpected_region_count` refusal with `n` regions; the document
    /// is byte for byte as it was.
    fn refused_count(&mut self, method: &str, params: Value, n: u64) -> Value {
        let before = self.doc.save();
        let depth = self.doc.undo_depth();
        let r = self.call(method, params);
        let err = r
            .error
            .unwrap_or_else(|| panic!("{method} was accepted: {:?}", r.result));
        assert_eq!(err.code, codes::REFUSED, "{err:?}");
        let data = err.data.expect("refusal data");
        assert_eq!(data["refusal"], "unexpected_region_count", "{data}");
        assert_eq!(
            data["detail"],
            json!({ "expected": 1, "region_count": n }),
            "{data}"
        );
        assert_eq!(self.doc.save(), before, "the document is as it was");
        assert_eq!(self.doc.undo_depth(), depth);
        data
    }

    /// Invalid params that are about `expect`, not about an unknown field.
    fn invalid_expect(&mut self, method: &str, params: Value) {
        let before = self.doc.save();
        let r = self.call(method, params.clone());
        let err = r
            .error
            .unwrap_or_else(|| panic!("{method} accepted: {params}"));
        assert_eq!(err.code, codes::INVALID_PARAMS, "{err:?}");
        let text = format!("{err:?}");
        assert!(!text.contains("unknown field"), "{text}");
        assert!(text.contains("expect"), "{text}");
        assert_eq!(self.doc.save(), before);
    }

    /// A 1 x 1 x 1 box standing on the ground at the origin.
    fn a_box(&mut self) -> String {
        let rect = self.ok(RECT, ground_rect([0.0, 0.0], [1.0, 1.0]));
        let solid = self.ok(
            "hew.solid.extrude",
            json!({ "region": rect["region_id"], "distance": 1.0 }),
        );
        solid["object_id"].as_str().expect("id").to_string()
    }
}

fn expecting(mut params: Value) -> Value {
    params["expect"] = json!("one_region");
    params
}

fn ground_rect(a: [f64; 2], b: [f64; 2]) -> Value {
    json!({ "plane": { "ground": true },
            "corner_a": [a[0], a[1], 0.0], "corner_b": [b[0], b[1], 0.0] })
}

fn ground_line(points: &[[f64; 2]]) -> Value {
    let points: Vec<Value> = points.iter().map(|p| json!([p[0], p[1], 0.0])).collect();
    json!({ "plane": { "ground": true }, "points": points })
}

fn corner_to_corner() -> Value {
    let mut params = ground_line(&[
        [0.0, 0.0],
        [1.0, 0.0],
        [1.0, 1.0],
        [0.5, 1.5],
        [0.0, 1.0],
        [0.0, 0.0],
    ]);
    params["detached"] = json!(true);
    params
}

fn bowtie() -> Value {
    ground_line(&[[0.0, 0.0], [1.0, 1.0], [1.0, 0.0], [0.0, 1.0], [0.0, 0.0]])
}

fn region_count(result: &Value) -> u64 {
    result["region_ids"].as_array().expect("region_ids").len() as u64
}

#[test]
fn a_detached_outline_running_corner_to_corner_refuses_with_two_regions() {
    let mut s = Spec::new();
    s.a_box();
    s.refused_count(LINE, expecting(corner_to_corner()), 2);
    assert_eq!(region_count(&s.ok(LINE, corner_to_corner())), 2, "as today");
}

#[test]
fn a_bowtie_refuses_with_two_regions() {
    let mut s = Spec::new();
    s.refused_count(LINE, expecting(bowtie()), 2);
    assert_eq!(region_count(&s.ok(LINE, bowtie())), 2, "as today");
}

#[test]
fn a_refusal_inside_a_transaction_rolls_it_all_back() {
    let mut s = Spec::new();
    let before = s.doc.save();
    let r = s.call(
        "hew.doc.transact",
        json!({ "commands": [
            { "method": RECT, "params": ground_rect([5.0, 5.0], [6.0, 6.0]) },
            { "method": LINE, "params": expecting(bowtie()) }
        ] }),
    );
    let data = r.error.expect("refused").data.expect("data");
    assert_eq!(data["refusal"], "unexpected_region_count", "{data}");
    assert_eq!(data["failed_index"], 1, "{data}");
    assert_eq!(s.doc.save(), before);
}

/// One command drawing one closed shape on empty ground, for each of the
/// five draw commands.
fn single_shapes() -> Vec<(&'static str, Value)> {
    vec![
        (
            LINE,
            ground_line(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 0.0]]),
        ),
        (RECT, ground_rect([0.0, 0.0], [1.0, 1.0])),
        (
            CIRCLE,
            json!({ "plane": { "ground": true }, "center": [0, 0, 0], "radius": 0.5 }),
        ),
        (
            POLYGON,
            json!({ "plane": { "ground": true }, "center": [0, 0, 0], "radius": 0.5, "sides": 6 }),
        ),
        (
            ARC,
            json!({ "plane": { "ground": true }, "center": [0, 0, 0], "radius": 0.5,
                    "start_angle": 0.0, "end_angle": PI / 2.0, "close": "pie" }),
        ),
    ]
}

#[test]
fn every_draw_command_accepts_expect_when_it_makes_one_region() {
    for (method, params) in single_shapes() {
        for detached in [false, true] {
            let mut s = Spec::new();
            let mut params = expecting(params.clone());
            if detached {
                params["detached"] = json!(true);
            }
            let result = s.ok(method, params);
            assert_eq!(region_count(&result), 1, "{method}: {result}");
            assert!(result["region_id"].is_string(), "{method}: {result}");
        }
    }
}

/// Each of the closed-shape commands drawn into a sketch that already
/// holds a line across it: the line splits the shape in two.
#[test]
fn every_closed_draw_command_refuses_when_a_line_splits_its_shape() {
    for (method, params) in single_shapes().into_iter().filter(|(m, _)| *m != LINE) {
        let cut = ground_line(&[[-1.0, 0.2], [2.0, 0.2]]);
        let into_the_cut_sketch = |s: &mut Spec| {
            let line = s.ok(LINE, cut.clone());
            let mut params = params.clone();
            params["plane"] = json!({ "sketch": line["sketch"] });
            params
        };

        let mut plain = Spec::new();
        let today = into_the_cut_sketch(&mut plain);
        assert_eq!(region_count(&plain.ok(method, today)), 2, "{method}");

        let mut s = Spec::new();
        let refused = expecting(into_the_cut_sketch(&mut s));
        s.refused_count(method, refused, 2);
    }
}

#[test]
fn an_open_line_counts_zero_regions() {
    let mut s = Spec::new();
    s.refused_count(LINE, expecting(ground_line(&[[0.0, 0.0], [1.0, 0.0]])), 0);
}

#[test]
fn an_open_arc_counts_zero_regions() {
    let mut s = Spec::new();
    s.refused_count(
        ARC,
        expecting(
            json!({ "plane": { "ground": true }, "center": [0, 0, 0], "radius": 0.5,
                          "start_angle": 0.0, "end_angle": PI / 2.0 }),
        ),
        0,
    );
}

fn public(doc: &Document, entity: EntityRef) -> String {
    api::ids::public_id(&entity, doc.sid_of(&entity).expect("a stable id"))
}

/// The unit cube's floor and four walls as raw faces that have not closed
/// into a solid, so that a drawn lid closes them.
fn open_box(doc: &mut Document) {
    let p = |x: f64, y: f64, z: f64| Point3::new(x, y, z);
    let (a, b, c, d) = (p(0., 0., 0.), p(1., 0., 0.), p(1., 1., 0.), p(0., 1., 0.));
    let (a1, b1, c1, d1) = (p(0., 0., 1.), p(1., 0., 1.), p(1., 1., 1.), p(0., 1., 1.));
    for corners in [
        [a, b, c, d],
        [a, b, b1, a1],
        [b, c, c1, b1],
        [c, d, d1, c1],
        [d, a, a1, d1],
    ] {
        let s = doc.add_sketch(Plane::from_polygon(&corners).unwrap());
        doc.begin_sketch_gesture(s).unwrap();
        let sk = doc.sketch_mut(s).unwrap();
        for i in 0..4 {
            sk.add_segment(corners[i], corners[(i + 1) % 4]).unwrap();
        }
        doc.end_sketch_gesture(s).unwrap();
        public(doc, EntityRef::Sketch(s));
    }
}

fn lid() -> Value {
    json!({ "plane": { "origin": [0, 0, 1], "normal": [0, 0, 1] },
            "corner_a": [0, 0, 1], "corner_b": [1, 1, 1] })
}

/// The count is what the result lists, whether or not the same gesture
/// closed a solid: a lid that lists one region passes and keeps its solid,
/// and any other count refuses and closes nothing.
#[test]
fn a_draw_that_also_closes_a_solid_is_counted_by_the_regions_it_lists() {
    let mut plain = Spec::new();
    open_box(&mut plain.doc);
    let today = plain.ok(RECT, lid());
    assert!(today["solid"]["object_id"].is_string(), "{today}");
    let n = region_count(&today);

    let mut s = Spec::new();
    open_box(&mut s.doc);
    if n == 1 {
        let result = s.ok(RECT, expecting(lid()));
        assert!(result["solid"]["object_id"].is_string(), "{result}");
    } else {
        s.refused_count(RECT, expecting(lid()), n);
        assert!(s.doc.visible_object_ids().is_empty());
    }
}

/// A closing line lists no region of its own, although it closes a solid.
#[test]
fn a_closing_line_that_lists_no_region_refuses_and_closes_nothing() {
    let apex = [0.5, 0.5, 1.0];
    let corners = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
    ];
    let edge = |q: [f64; 3]| {
        let n = [q[1] - apex[1], apex[0] - q[0], 0.0];
        json!({ "plane": { "origin": q, "normal": n }, "points": [q, apex] })
    };
    let pyramid = |s: &mut Spec| {
        s.ok(RECT, ground_rect([0.0, 0.0], [1.0, 1.0]));
        for q in &corners[..3] {
            s.ok(LINE, edge(*q));
        }
    };

    let mut plain = Spec::new();
    pyramid(&mut plain);
    let today = plain.ok(LINE, edge(corners[3]));
    assert!(today["solid"]["object_id"].is_string(), "{today}");
    assert_eq!(region_count(&today), 0, "{today}");

    let mut s = Spec::new();
    pyramid(&mut s);
    s.refused_count(LINE, expecting(edge(corners[3])), 0);
    assert!(s.doc.visible_object_ids().is_empty());
}

#[test]
fn expect_with_a_face_target_is_invalid() {
    let mut s = Spec::new();
    let object = s.a_box();
    let face = json!({ "face": { "object": object, "at": [0.5, 0.5, 1.0] } });
    let shapes = [
        (
            LINE,
            json!({ "points": [[0.2, 0.2, 1], [0.8, 0.2, 1], [0.8, 0.8, 1], [0.2, 0.2, 1]] }),
        ),
        (
            RECT,
            json!({ "corner_a": [0.2, 0.2, 1], "corner_b": [0.8, 0.8, 1] }),
        ),
        (CIRCLE, json!({ "center": [0.5, 0.5, 1], "radius": 0.2 })),
        (
            POLYGON,
            json!({ "center": [0.5, 0.5, 1], "radius": 0.2, "sides": 6 }),
        ),
        (
            ARC,
            json!({ "center": [0.5, 0.5, 1], "radius": 0.2,
                    "start_angle": 0.0, "end_angle": PI, "close": "segment" }),
        ),
    ];
    for (method, mut params) in shapes {
        params["plane"] = face.clone();
        s.invalid_expect(method, expecting(params));
    }
}

#[test]
fn any_other_value_of_expect_is_invalid() {
    for value in [json!("two_regions"), json!(""), json!(1), json!(true)] {
        for (method, mut params) in single_shapes() {
            let mut s = Spec::new();
            params["expect"] = value.clone();
            s.invalid_expect(method, params);
        }
    }
}

#[test]
fn without_expect_the_repros_draw_as_today() {
    let mut s = Spec::new();
    assert_eq!(region_count(&s.ok(LINE, bowtie())), 2);
    let open = s.ok(LINE, ground_line(&[[3.0, 0.0], [4.0, 0.0]]));
    assert_eq!(region_count(&open), 0);
}

/// A closed triangle and a bowtie on the top face of the unit box.
fn on_top(face: &Value, points: &[[f64; 2]]) -> Value {
    let points: Vec<Value> = points.iter().map(|p| json!([p[0], p[1], 1.0])).collect();
    json!({ "plane": face, "points": points })
}

const FACE_TRIANGLE: [[f64; 2]; 4] = [[0.2, 0.2], [0.8, 0.2], [0.8, 0.8], [0.2, 0.2]];
const FACE_BOWTIE: [[f64; 2]; 5] = [[0.2, 0.2], [0.8, 0.8], [0.8, 0.2], [0.2, 0.8], [0.2, 0.2]];

/// `detached: true` on a face makes a detached sketch, which lists its
/// regions; so does any draw on a locked Object's face, which detaches
/// without being asked. `expect` counts them.
#[test]
fn a_detached_draw_on_a_face_is_counted() {
    for locked in [false, true] {
        let mut s = Spec::new();
        let object = s.a_box();
        if locked {
            s.ok("hew.entity.lock", json!({ "targets": [object] }));
        }
        let face = json!({ "face": { "object": object, "at": [0.5, 0.5, 1.0] } });
        let params = |points: &[[f64; 2]]| {
            let mut params = expecting(on_top(&face, points));
            if !locked {
                params["detached"] = json!(true);
            }
            params
        };
        s.refused_count(LINE, params(&FACE_BOWTIE), 2);
        let result = s.ok(LINE, params(&FACE_TRIANGLE));
        assert_eq!(region_count(&result), 1, "locked {locked}: {result}");
    }
}
